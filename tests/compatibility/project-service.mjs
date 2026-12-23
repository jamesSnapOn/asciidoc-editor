import {existsSync} from "node:fs";
import {delimiter, join, resolve} from "node:path";
import { fileURLToPath } from "node:url";

const repository = fileURLToPath(new URL("../../", import.meta.url));

// Build once with cargo build --locked --manifest-path service/Cargo.toml.
export const projectService = process.env.EDITOR_PROJECT_SERVICE ?? fileURLToPath(
    new URL("../../service/target/debug/asciidoc-project" + (process.platform === "win32" ? ".exe" : ""), import.meta.url)
);

// The web build the project service serves. `python3 tools/quiet-build.py build`
// writes it to target/preview. Set EDITOR_DIST to test another build.
export const editorDist = resolve(process.env.EDITOR_DIST ?? join(repository, "target/preview"));

const onPath = name => (process.env.PATH ?? "").split(delimiter)
    .some(folder => folder && existsSync(join(folder, name)));

// Without ASCIIDOCTOR_PDF the service looks for asciidoctor-pdf on PATH and then
// in target/pdf-gems below its working folder, which children inherit from here.
export const canPublish = Boolean(process.env.ASCIIDOCTOR_PDF)
    || ["asciidoctor-pdf", "asciidoctor-pdf.bat"].some(onPath)
    || existsSync(join(process.cwd(), "target/pdf-gems/bin/asciidoctor-pdf"));

// Arguments for the project service. Without a publisher the service starts
// with --no-pdf, and the suites skip their PDF checks.
export const publisherArgs = process.env.ASCIIDOCTOR_PDF
    ? ["--asciidoctor-pdf", process.env.ASCIIDOCTOR_PDF]
    : canPublish ? [] : ["--no-pdf"];

// For a suite that runs the publisher itself. The copy in target/pdf-gems only
// works with its gem folder set, as the service does when it uses it.
const repositoryGems = join(process.cwd(), "target/pdf-gems");
export const publisherCommand = process.env.ASCIIDOCTOR_PDF
    ? {file: process.env.ASCIIDOCTOR_PDF, env: process.env}
    : ["asciidoctor-pdf", "asciidoctor-pdf.bat"].some(onPath)
        ? {file: "asciidoctor-pdf", env: process.env}
        : canPublish
            ? {file: join(repositoryGems, "bin/asciidoctor-pdf"),
               env: {...process.env, GEM_HOME: repositoryGems, GEM_PATH: repositoryGems}}
            : null;
