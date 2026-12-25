# Embed AsciiDoc Editor in a web page

The editor is a Rust and WebAssembly component built with
[Leptos](https://leptos.dev), [asciidoc-parser](https://crates.io/crates/asciidoc-parser)
and [asciidoc-html5](https://crates.io/crates/asciidoc-html5).
It includes a rich text editor, a source view and TypeScript declarations.

To use the code in this checkout, run `./build-package.sh` from the repository
root. It writes the JavaScript module, WebAssembly and types to `pkg/`.
The WebAssembly file includes the stylesheets. Keep it beside the module.
The version from `npm install asciidoc-editor` may differ from this checkout.

## Add the editor to a page

Serve this example from the directory containing `pkg/`. If you're using
the npm package with a bundler, import from `"asciidoc-editor"` instead.
The module locates its WebAssembly file relative to `import.meta.url`.

```html
<div id="editor" style="height: 34rem"></div>
<output id="count"></output>

<script type="module">
  import init, { mount } from "./pkg/asciidoc_editor.js";

  await init();
  const editor = mount("#editor", { value: "= Title\n\nWords.\n" });
  const count = document.querySelector("#count");
  editor.onChange(text => {
    count.textContent = text.length + " characters";
  });
</script>
```

Give the container a height. The editor defaults to `height: 100%` and
`min-height: 20rem`. Set your own height outside any CSS `@layer` so the
editor's unlayered defaults don't override it.

The repository includes examples in `demo/minimal.html`, `demo/index.html`
and `demo/themed.html`. To try them, copy only `demo/` and `pkg/` into a
temporary directory and serve it locally.

```sh
example=$(mktemp -d)
cp -R demo pkg "$example/"
python3 -m http.server 8000 --bind 127.0.0.1 --directory "$example"
```

Open [the demo](http://127.0.0.1:8000/demo/) in a browser. Stop the
server with **Ctrl+C**.

For TypeScript, the generated declarations use `[Symbol.dispose]()`.
Include `ESNext` in `lib` or enable `skipLibCheck` if the compiler
can't resolve that symbol.

## Mount options

Call `mount(target, options?)` with an element or a CSS selector.
The element keeps its existing classes.

| Option | Default | Purpose |
| --- | --- | --- |
| `value` | Sample document | Initial AsciiDoc text. Use `""` for a blank page. |
| `autosave` | Off | A `localStorage` key. With no `value`, the editor restores the draft saved under this key. |
| `richText` | `true` | Set to `false` to start in Source. |
| `onFile` | Off | [Handle files](#files-and-relative-paths) pasted, dropped or selected by the writer. |
| `baseUrl` | Page URL | Resolve relative image and link paths. |
| `project` | Off | [Connect project files](#connecting-a-project), browsing, navigation and saves. |
| `pdfPreview` | Off | [Connect a PDF service](#pdf-preview). |
| `toolbar` | All commands | [Show or hide commands](#toolbar). |
| `theme` | `"dark"` | Choose `"dark"`, `"light"` or `"auto"`. See [Theming](#theming). |

An unknown toolbar ID or theme makes `mount` throw an error.

## Read and update the document

Keep the object returned by `mount` for as long as the editor is in use.

| Method | Effect |
| --- | --- |
| `editor.value()` | Return the current AsciiDoc text. |
| `editor.setValue(source)` | Replace the text and retain the current document's identity. |
| `editor.onChange(callback)` | Call the function with the current text and subsequent changes. |
| `editor.destroy()` | Remove the editor so the host can reuse the element. |

The editor uses LF internally. For a CRLF document, `value()` and
`onChange` restore the original line endings.

## Files and relative paths

The default image picker accepts PNG, JPEG and SVG. Writers can embed
these images as `data:` URIs. Set `onFile` to handle selected files in your
app. For a paste or drop, the editor calls the function once per file,
in order. Return the AsciiDoc to insert below the current block, either
as a string or a promise. This example assumes an upload service that
returns a path suitable for an AsciiDoc image or link.

```js
mount("#editor", {
  value: "",
  baseUrl: "/files/",
  onFile: async (file) => {
    const body = new FormData();
    body.append("file", file);
    const response = await fetch("/upload", { method: "POST", body });
    if (!response.ok) throw new Error(await response.text());
    const { path } = await response.json();
    return file.type.startsWith("image/")
      ? `image::${path}[${file.name}]`
      : `link:${path}[${file.name}]`;
  },
});
```

Return an empty string or no value to skip insertion. If the callback
throws or the promise rejects, the editor shows the error in the status
bar. When replacing an image, returning `image::target[...]` changes its
target.

The preview frame normally resolves relative links and images against
the host page. With `baseUrl: "/files/"`, `image::assets/a.png[]` loads
from `/files/assets/a.png`. The source keeps the original relative path.

## Connecting a project

A project needs the opening text (`value`), its path (`project.document`)
and a function to read files (`project.read`). This example also lets the
writer browse, navigate and save. Your application supplies `repository`,
`library` and `router`. See `tests/compatibility/hosted-project-workflows.mjs`
in the repository for a working example with two independent editors.

```js
// The host chooses the repository, publication and current user.
const file = await repository.open("manuals/guide.adoc");
const editor = mount("#editor", {
  value: file.source,
  baseUrl: "/files/manuals/",
  project: {
    name: "Product guides",
    document: file.document,
    revision: file.revision,
    assetsRoot: "/files/",
    read: (owner, target) => repository.resolve(owner, target),
    list: (owner, folder, kind) => library.list(owner, folder, kind),
    url: (owner, target) => router.editorUrl(owner, target),
    save: (document, revision, source) =>
      repository.saveIfCurrent(document, revision, source),
  },
});
```


The owner is the document that refers to a file. For example, an owner
at `manuals/guide.adoc` might include `../topics/start.adoc`. The project
path of the included file is `topics/start.adoc`.

| Property or callback | Contract |
| --- | --- |
| `read(owner, target)` | Resolve the target relative to the owner. Return a promise for `{document, source, revision?}`. |
| `list(owner, folder, kind)` | Return a promise for an array of `{name, path, target?}`. Start at folder `""`. Paths are relative to the project root. Only files have a target relative to the owner. Kinds are `document`, `source`, `image`, `artwork`, `audio` and `video`. |
| `url(owner, target)` | Return a same-origin HTTP(S) editor URL synchronously, or `undefined` for unavailable destinations. Supply both `list` and `url` to enable the project button. The editor adds the section fragment for cross-references. |
| `save(document, revision, source)` | Check the revision and save the exact submitted text in one atomic operation. Resolve to the new nonempty revision string. Reject with a message for the writer on failure. The editor keeps the draft and previous revision. A file needs both a revision and a save callback to be writable. |
| `create(document, source)` | Optional. Write a new file at this project path, and make the folders it needs. Resolve to its path. Reject with a message for the writer when the name is taken. Never replace a file. With `list` and `url`, this makes **New document** save in the project. |
| `importFile(folder, file)` | Optional. Copy a `File` into this project folder, which may not exist yet. Resolve to the path of the copy, which can have another name. Never replace a file. With `list`, this shows **Import files…** and saves picked images in the project. |
| `project.assetsRoot` | Optional same-origin directory ending in `/` for project icons and diagnostic paths. Set `baseUrl` to the opening file's directory for media. Use `importFile` to save images in the project, or `onFile` to handle uploads yourself. `onFile` comes first when both are set. |
| `project.composeOnOpen` | Set to `true` to expand included topics immediately, even in a writable file. |
| `project.initialAnchor` | Identify the section to open in the document. |

The host must enforce access permissions, path limits and revision checks
on every operation. Use a separate autosave key for each draft. Each editor
keeps its own callbacks, undo history, revisions and included files. To switch
documents, finish any saves, keep a copy of outstanding drafts, call
`editor.destroy()` and mount the next document.

## PDF preview

Set `pdfPreview.endpoint` to a same-origin service that accepts a JSON
`POST` body such as `{ "source": "= Guide" }`. For a new or locally opened
draft, the request can also contain a `document` filename. Return
`application/pdf` on success. On failure, return a non-success HTTP status
and JSON such as `{ "error": "Missing template" }`.

The optional `pdfPreview.templates` array lets writers choose a template.
Each entry needs `id` and `label`. Set `doctype`, `theme` and `themesdir`
as needed. See the package's `DocumentTemplate` and `MountOptions` types
for style and running text settings.

## Toolbar

Use `show` to select commands or groups. The editor applies `hide` to that
selection. These options also control commands inside menus.

```js
// Hide branding and file commands when the host handles saving.
mount("#editor", { toolbar: { hide: ["brand", "file"] } });

// Alternatively, keep only formatting, Undo and Redo.
mount("#another-editor", { toolbar: { show: ["format", "history"] } });
```

| Group | IDs | Purpose |
|---|---|---|
| | `brand` | the "AsciiDoc" label |
| | `mode` | the Rich text / Source switch |
| `format` | `bold`, `italic`, `link`, `code`, `textStyles` | inline formatting (rich text only) |
| `lists` | `bulletList`, `admonition`, `numberedList` | lists, and the note admonition (rich text only) |
| `blocks` | `body`, `quote`, `codeBlock`, `headings` | block styles in Rich text, with `headings` controlling levels 1–5, section insertion and the outline |
| `history` | `undo`, `redo` | change history |
| `insert` | `table`, `rule`, `pageBreak`, `image`, `insertBlock`, `inlineElement` | insert blocks and inline elements |
| `file` | `newDocument`, `documentSettings`, `documentAttributes`, `findReplace`, `open`, `saveAdoc`, `exportHtml`, `pdfPreview` | create, configure, search, open, save, and preview a document |

The toolbar disappears when no commands remain. Hiding a command leaves
its keyboard shortcut and the selection's **Properties** available.
Hide `mode` to keep the initial view chosen by `richText`.

## Theming

The standalone editor follows the system by default. Its globe menu saves
the interface language and appearance in `localStorage["ade_settings"]`,
with the side panel's sizes and the start screen's project list. In the
desktop app, they're saved in the app's `settings.json` instead. Earlier
versions kept the choices in the `ade_language` and `ade_theme` cookies. In
the browser, the first start copies them into `ade_settings`. In the
desktop app, the start screen copies them into `settings.json` the first
time it opens and then deletes the cookies. The editor no longer writes
those cookies.
An embedded editor doesn't read or save these settings. It defaults to dark
mode. Set `theme: "auto"` to follow `prefers-color-scheme`.
The document page stays white unless you override its preview colours.
Set CSS custom properties on the editor element or an ancestor.

```css
#editor {
  --ade-bg: #fff;
  --ade-accent: #a9434b;
  --ade-preview-link: #a9434b;
}

@media (prefers-color-scheme: dark) {
  #editor {
    --ade-bg: #1e191b;
    --ade-accent: #e08a79;
    --ade-preview-bg: #272022;
    --ade-preview-fg: #f3e9e5;
    --ade-preview-scheme: dark;
  }
}
```


### Interface colours

| Property | Dark | Light | Use |
|---|---|---|---|
| `--ade-bg` | `#1b1f24` | `#ffffff` | source pane and main background |
| `--ade-bg-raised` | `#22272e` | `#f7f9fa` | toolbar, status bar, panels |
| `--ade-bg-context` | `#1e242c` | `#edf0f3` | workspace around the document |
| `--ade-border` | `#343b45` | `#dce1e6` | borders and separators |
| `--ade-fg` | `#d5dae1` | `#24313d` | text |
| `--ade-fg-dim` | `#8b95a3` | `#5b6976` | hints, labels, the status bar |
| `--ade-fg-hover` | `#fff` | `#000` | a button's text under the pointer |
| `--ade-accent` | `#7fb4ff` | `#086b60` | active buttons, focus, the caret |
| `--ade-accent-fg` | `#10151c` | `#fff` | text on the accent |
| `--ade-button-bg` | `#2b313a` | `#fff` | buttons and chips |
| `--ade-input-bg` | `#10151c` | `#fff` | the panels' text fields |
| `--ade-danger` | `#ff9d9d` | `#cf222e` | delete buttons |
| `--ade-danger-border` | `#5b3138` | `#f3b8bd` | delete button border |
| `--ade-danger-bg` | `#4a262c` | `#ffebe9` | a delete button under the pointer |
| `--ade-warn` | `#e6c07b` | `#9a6700` | warnings in the status bar |
| `--ade-selection` | `rgba(127,180,255,.28)` | `#c0e8e2` | selected source |
| `--ade-shadow` | `rgba(0,0,0,.35)` | `rgba(31,35,40,.15)` | under the panels |
| `--ade-syntax-heading`, `-delim`, `-verbatim`, `-attr`, `-title`, `-admonition`, `-marker`, `-bold`, `-italic`, `-code` | | | the source highlighting |

### Fonts and spacing

| Property | Default | Use |
|---|---|---|
| `--ade-radius` | `5px` | buttons and fields |
| `--ade-font` | `system-ui, -apple-system, "Segoe UI", sans-serif` | the interface |
| `--ade-font-size` | `13px` | interface and smaller labels |
| `--ade-mono-font` | `ui-monospace, "SF Mono", "JetBrains Mono", Menlo, Consolas, monospace` | the source pane |
| `--ade-mono-size` | `13.5px` | the source pane |
| `--ade-mono-line` | `1.6` | the source pane's line height |
| `--ade-pad` | `1rem` | the source pane's padding |

### Document colours and fonts

The editor copies these values into the preview frame on load, on each
render and when the system colour scheme changes. If your app switches
themes itself, the next render picks up the changes. The editor ignores
values that could break a CSS declaration.

| Property | Default | Use |
|---|---|---|
| `--ade-preview-bg` | `#fff` | the page |
| `--ade-preview-fg` | `rgba(0,0,0,.8)` | text, table cells |
| `--ade-preview-strong` | `rgba(0,0,0,.85)` | the document title, quotes, a lead paragraph |
| `--ade-preview-muted` | `rgba(0,0,0,.6)` | admonition text, attributions |
| `--ade-preview-heading` | `#ba3925` | section headings |
| `--ade-preview-title` | `#7a2518` | block titles, the table of contents' title |
| `--ade-preview-link` | `#2156a5` | links |
| `--ade-preview-code` | `rgba(0,0,0,.9)` | code text |
| `--ade-preview-code-bg` | `#f7f7f8` | code and listing blocks |
| `--ade-preview-surface` | `#f8f8f7` | table heads and stripes, sidebars, the table of contents |
| `--ade-preview-border` | `#dddddf` | rules, table and block borders |
| `--ade-preview-accent` | `#7fb4ff` | the editable block under the pointer, in focus, and where a new one would go |
| `--ade-preview-font` | `"Noto Serif", "DejaVu Serif", serif` | text |
| `--ade-preview-heading-font` | `"Open Sans", "DejaVu Sans", sans-serif` | headings |
| `--ade-preview-heading-weight` | `300` | headings |
| `--ade-preview-mono-font` | `"Droid Sans Mono", "DejaVu Sans Mono", monospace` | code |
| `--ade-preview-scheme` | `light` | scrollbars and form controls |

## Content Security Policy

The editor loads a JavaScript module and compiles WebAssembly. It uses
constructed stylesheets for both the page and the document frame. For a
host with a strict policy, move the example's inline script and height
rule into separate same-origin files. See `demo/themed.html` in the
repository for a working example.

| Directive | Allow | Purpose |
| --- | --- | --- |
| `script-src` | `'self' 'wasm-unsafe-eval'` | Load the module and compile WebAssembly. |
| `connect-src` | `'self'` | Fetch WebAssembly and call the local PDF endpoint. |
| `style-src` | `'self'` | Load the host's stylesheet. |
| `img-src` | `'self' data:` | Display local and embedded images. |
| `base-uri` | `'self'` | Use a same-origin `baseUrl`. |
| `frame-src` | `blob:` | Display a PDF when PDF preview is enabled. |

For a same-origin editor with embedded images and PDF preview, the
combined policy can look like this.

```text
default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self';
style-src 'self'; img-src 'self' data:; base-uri 'self'; frame-src blob:
```

The document frame uses `srcdoc` and inherits the page's policy.
A strict `style-src` can block inline styles in the rendered document,
including some table widths. It can also block the fallback style elements
used in browsers without constructed stylesheets.

## Licence

MIT. See `LICENSE`.
