# Startup and Desktop Releases Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** The editor starts the same way everywhere, and each push to `main` publishes Windows and Mac apps.

**Architecture:** The service crate gains native dialogs and a start screen mode built on the existing `Launcher`. A missing publisher becomes a message, not a startup error. `cargo review` gains a Mac package beside the Windows one, and one workflow builds, checks and publishes both.

**Tech Stack:** Rust, hyper, Tauri 2, rfd, Trunk, PowerShell, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-23-startup-and-desktop-releases-design.md`

## Global Constraints

- The user makes all commits. Never run `git add`, `git commit` or `git push`.
- Follow AGENTS.md: synthetic fixtures, no sample names, core browser checks need only Node.js, Chrome, Playwright and repository builds.
- Every new user-facing string has a Swedish entry in `assets/sv.tsv`.
- `cargo project --project-root … --document …` keeps working unchanged.
- Release tags start with `desktop-v`, never `v`.

## Review Focus

1. No Ruby, no gems or neither: the project opens and **PDF preview** explains. Task 1.
2. The start screen hands over to a project on another port in a real browser. Task 2.
3. A page on another site asks the start screen to open a dialog: refused. Task 2.
4. The Mac app starts from Finder, with a bare `PATH`, from a path with spaces. Task 4.
5. One platform fails: nothing is published. Task 5.

## Tasks

- [x] **1. Optional publisher.** `service/src/config.rs`, `publishing.rs`, `http.rs`. `Config.pdf_missing: Option<&'static str>` is set by `prepare()`. An explicit `--asciidoctor-pdf` that doesn't exist is still an error. Tests: `a_project_opens_without_a_publisher` (Rust), `test_missing_publisher_explains_itself` (Python).
- [x] **2. Start screen from `cargo project`.** `service/src/dialogs.rs` (shared with Tauri), `service/src/start_screen.rs`, `main.rs`, `Launcher::serve(dist, settings, desktop, port)`, `Gate::authorize`. Tests: `tests/test_start_screen.py`, `tests/compatibility/project-launcher-workflows.mjs` in the core run.
- [x] **3. `tools/run-windows-app.ps1`.** It mirrors `run-mac-app.sh`. `-BuildOnly` skips the start.
- [x] **4. `cargo review --mac`.** `tools/review/src/mac.rs`, `publisher.rs` (Ruby per platform), `main.rs` (`--jobs`, optimised web build). The host also looks in `Contents/Resources/runtime`.
- [x] **5. `.github/workflows/desktop.yml`.** Replaces `windows-review.yml`. Jobs: `windows`, `mac`, and `release`, which needs both and runs only for `main`.
- [x] **6. Docs.** README, `docs/development.md`, `docs/asciidoc-compatibility.md`, AGENTS.md.
- [x] **7. Verify.** All Rust and Python suites, the core browser checks, the Mac package started from a new folder with a bare environment, and a Windows cross-build.
