# Design: startup on every platform, and desktop releases

Status: approved · 2026-12-23

## Intent

Starting the editor works the same way on Windows, on macOS and in a
browser, and the docs describe what really happens. Every push to `main`
produces desktop apps that anyone can download.

## What was wrong

- On a Mac, no project opened unless Asciidoctor PDF was installed, although
  the docs called it optional.
- `cargo project` needed `--project-root` and `--document`, although the
  start screen can now open and create projects.
- The README described an `AsciiDoc Editor.app` that nothing built, and
  there was no way to start the Windows app from a checkout except to
  package it.
- Packages contained an unoptimised web build.
- No workflow published the desktop app.

## Goals

1. A project always opens. Without a PDF publisher, **PDF preview** says
   what to install.
2. `cargo project` without options serves the start screen on port 8081.
   With `--project-root` and `--document` it opens that project directly, as
   before. Tests and unusual publishing setups use that form.
3. One script starts the desktop app from a checkout on each platform.
4. `cargo review --mac` builds a Mac app for Apple silicon that contains its
   own Ruby and Asciidoctor PDF, as the Windows ZIP does.
5. Each push to `main` tests, builds and publishes both apps as
   `desktop-v<version>-build.<run number>`. Nothing is published if either
   platform fails.

## Non-goals

- Code signing and notarization. The docs explain the warnings.
- Installers, automatic updates, Intel Macs and Linux packages.
- Including a project in the Mac app.

## Approaches

- **Start screen from `cargo project`.** Chosen: the service runs the
  existing launcher and shows native dialogs itself, so the page, the
  project list and the trust question are the ones the desktop app uses.
  Rejected: a folder picker in the page. A browser never reveals a folder's
  path, so the service couldn't publish PDFs from it.
- **Packages.** Chosen: extend `cargo review`, which already pins and checks
  the publisher. Rejected for now: Tauri's bundler, which would change how
  both apps find their `runtime` folder.
- **Releases.** Chosen: one numbered release for each push, so old builds stay and
  `releases/latest` always works. Rejected: one release that is
  overwritten. Tags don't start with `v`, because `v*` publishes to npm.

## Decisions made while building

- `cargo project` shares the desktop app's settings file, so both show the
  same **Recent projects**. `--settings` chooses another file.
- `--dist` defaults to `target/preview`, where every documented build goes.
- The loopback servers accept a top-level page load from another local
  port. The start screen needs it to hand over to a project. Requests from
  other sites, frames and scripts are still refused.
