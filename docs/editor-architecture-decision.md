# Architecture for an embeddable AsciiDoc editor

**Decision for the project boundary** · Use ports and adapters inside a single Rust/Wasm application. Keep authoring in the editor. Let each host select its content store, asset catalog, navigation and publisher at mount time. This gives us two independently testable integrations without introducing a distributed system.

## Why this boundary

The prototype used the PDF route to open a project, read nested topics, browse media and save documents. It was impossible to demonstrate managed editing in the absence of a PDF converter. A future host needs to offer a writer the same editing tools in multiple publication contexts.

Consider [a topic reused in two publications](https://docs.paligo.net/en/find-topics-and-publications-to-reuse.html). In our [Studio and Travel example](paligo-workflows.md#reference-exercise), each manual can supply its own value for a product attribute. The manuals own their values and placements. The topic owns its wording. Updating a product value should write the corresponding manual only. Editing the shared wording should write one topic, however many times it appears. This distinction also applies when two editors in different projects both have a file named `topics/start.adoc`.

## Options

| Approach | Fit for this editor |
| --- | --- |
| [Ports and adapters](https://alistair.cockburn.us/hexagonal-architecture) | Define each operation in the editor's terms. Run the same save rules against a local project, an in-memory test store and a future hosted store. Each adapter must translate results and pass shared tests. |
| Plugins alone | [ProseMirror plugins](https://github.com/ProseMirror/prosemirror-state/blob/master/src/plugin.ts) illustrate how extensions can add view and transaction behavior. Hooks could add a picker, but every save path would still need a common contract for ownership, conflicts and retries. |
| [Presentation, domain and data layers](https://martinfowler.com/bliki/PresentationDomainDataLayering.html) | Separating UI from storage helps testing. Layer names alone leave open who defines the storage interface. Put that responsibility with the editor and use layers within modules where useful. |
| Separate services | A publisher may need its own deployment. Splitting every capability now introduces network failure modes and [deployment overhead](https://martinfowler.com/bliki/MonolithFirst.html). Revisit when a capability needs independent scaling or release cycles. |

## What ships in this change

The [public JavaScript mount](../src/lib.rs) and [desktop entry point](../src/main.rs) compose the same editor. The [project interfaces](../src/project.rs) use ordinary Rust values and futures. The parser sees a synchronous snapshot of the [included files](../src/include_edit/compose.rs). The browser fills that cache asynchronously outside parser locks. Neither the parser nor the project interfaces depend on HTTP endpoints.

The [Tauri host](../src-tauri/src/main.rs) opens a trusted folder and manual or uses the supplied project copy. Since then, a start screen has replaced that folder-and-document flow. The writer reopens, opens or creates a project there, and the host starts a project service for it. See [Open a project](../README.md#open-a-project). Each open project gets a [Rust project service](../service/src/lib.rs) on a private loopback port. A one-use launch address establishes the webview session. All document tabs in the window share that session and the service’s file locks. Closing the last window for a project drops the service. The browser command `cargo project` runs the same library as a standalone process. The host grants the webview no general filesystem or shell commands.

The [desktop workspace](../assets/workspace-tabs.js) mounts each open document in the same WASM runtime. A tab keeps its own selection, scroll position, undo history and draft. A project and a relative file path identify a document. The [save listener](../src/workspace.rs) updates clean copies of a file in other tabs only when the previous revisions match. A conflicting draft keeps its edits and the normal revision check still applies on save.

The [browser folder adapter](../assets/browser-folder.js) resolves images and other media against the selected folder before the canvas loads them. It keeps file handles in memory and scopes them to the folder grant. A project served over HTTP uses its own asset URLs.

The local adapter sets `composeOnOpen` for desktop projects. The writer sees assembled topics even when the host supplies file revisions for saving. The [portable publisher](../service/src/publishing.rs) resolves includes and media from disk using the manual's directory and project themes. Save included edits before proofing. Template copies live separately in the selected project's `.editor-templates` folder. This is a trusted local publishing environment. Asciidoctor's file access during publishing is broader than the project browser's file permissions.

```text
Standalone page             Local project page              Embedding application
       │                            │                                │
       └────────────────────────── mount ────────────────────────────┘
                                     │
                    Rich text, editing commands, undo
                                     │
               Opening buffer + per-owner include buffers
                                     │
           Reader       Catalog       Navigation      Writer
              ▲             ▲              ▲             ▲
              └─────────────┴──────────────┴─────────────┘
                         supplied per editor
             Local HTTP adapter  or  host callbacks

     Optional publisher ← explicit proof request for a draft
```

| Responsibility | Editor contract | Current adapters |
| --- | --- | --- |
| Context and content | `Reader` resolves a target against its owner and returns the canonical path, text and optional revision. | [Local project HTTP](../src/local_project.rs) and [host callbacks](../src/project_adapter.rs). |
| Browse and reuse | `Catalog` supplies folders, document targets, snippets and media. `Navigation` supplies an editor URL when one exists. | A scoped local folder or host library. The project button needs both operations. Browsing an image requires only a catalog. |
| Identity and writes | `Writer` checks the expected revision and returns a fresh token. Tokens are opaque to the editor. | Existing files under the trusted project root, or host-defined persistence. Each owner needs its own revision and a configured writer. |
| Display and upload | `baseUrl` resolves media in the canvas. `assetsRoot` bounds trusted file icons. `onFile` handles incoming files. The editor respects [the active image directory](https://docs.asciidoctor.org/asciidoc/latest/macros/images-directory/). | Browser-relative resources, project assets, or a host file handler. The authorable target stays separate from the display URL. |
| Preview | `pdfPreview.endpoint` accepts a draft and returns a proof. The local profile can also verify heading destinations. | [Asciidoctor PDF client](../src/pdf_preview.rs) and a same-origin HTTP contract. A host without a publisher makes no proof requests. |
| Personal drafts | The [browser store](../src/storage.rs) recovers a desktop draft keyed to the selected document. | IndexedDB with fallback for older storage. Writable local sessions open the repository version and save explicitly. |

The initial extraction covers project resources. Browser storage, UI, and some publisher operations such as template creation still live in the web application. A CCMS can integrate through the [typed callback contract](embedding.md#connecting-a-project) now. It does not have to implement the Rust service's routes.

## Ownership and failure rules

- The host authenticates the user, checks every read and write, and maps project-relative paths to its resource identifiers. Clients must treat paths and targets as untrusted input. [Nested includes resolve relative to the including document](https://docs.asciidoctor.org/asciidoc/latest/directives/include/). A canonical owner path cannot contain parent traversal. An authored relative target can.
- A placement and its content have separate owners. Missing revisions keep included content visible and read-only. The opening document can still be edited as a local draft. Visual edits to included content remain subject to the editor's [source mapping coverage](asciidoc-compatibility.md).
- A save acknowledges the exact submitted snapshot. The [local server](../service/src/http.rs) accepts identical retries and returns HTTP 409 on conflict. A hosted implementation could use [conditional requests](https://www.rfc-editor.org/rfc/rfc9110.html#section-13.1.1). On failure, reject the callback and keep the writer's changes pending. No silent retry with a newer version.
- An included save runs one owner at a time. If one fails, earlier acknowledgements stand. Remaining changes stay pending. There is no multi-file transaction. A PDF request never saves content. The local publisher reads included files from disk, so save their edits before validating pagination.
- On a static page, opening the editor never probes a server. The local host advertises the project on its index page. Existing preview bookmarks continue to work. A standalone host can omit every project operation. Switching project identity means remounting. Late callbacks belong to their original editor.
- A local draft follows the document across publisher settings on the same origin. On first open, the matching legacy profile key serves as a fallback. Old drafts under other profile keys remain separate.

## Where the rest of the CCMS belongs

| Future workflow | Owner and next integration decision |
| --- | --- |
| Git, branching, review, approvals, locking, audit history | The repository host owns checkout, authorization and commits. Define how a host presents a conflict, offers comparison and starts a new revision. A returned save token alone provides no version history. |
| Reusable components, variants and translation | A content service should map stable IDs to the paths of a selected publication snapshot, expose usage information and distinguish editing a placement from changing shared text. Decide how to signal scope before shared changes. |
| Managed image library | The host supplies browsing, upload and display today. A future media service can own metadata, variants, rights and dependencies. Agree on durable references and version selection before adding replacement across publications. |
| Publishing and releases | A publishing service should receive a snapshot of every relevant owner and the template, report unresolved resources, and return a proof bound to those versions. Define review and release separately. |

Introduce a new operation when there is a concrete writer action, data contract, failure mode and test adapter for it. Avoid adding placeholder services to the editor.

## Verification

Run the [browser checks](development.md#desktop-workspace-check) with Source hidden. The [local case](../tests/compatibility/local-project-workflows.mjs) exercises static startup, read-only navigation and a writable temporary project without publishing. The [host case](../tests/compatibility/hosted-project-workflows.mjs) supplies two isolated stores with identical paths, nested mixed permissions, image selection, a rejected save, revision handoff and a delayed response after destruction. The [publishing workflows](../tests/compatibility/project-profiles.mjs) exercise real local files and proofs. Run Rust checks serially using the [low-resource commands](development.md#low-resource-local-checks).
