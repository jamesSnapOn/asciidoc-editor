import {execFileSync, spawnSync} from "node:child_process";
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {canPublish} from "./project-service.mjs";

const pdftotext = process.env.PDFTOTEXT ?? "pdftotext";

// Poppler is optional. Suites check pdfChecks before publishing a preview and
// reading its text, so a machine without it still runs the editing checks.
export const canReadPdfText = !spawnSync(pdftotext, ["-v"], {stdio: "ignore"}).error;
export const pdfChecks = canPublish && canReadPdfText;

// Page geometry, images and link annotations are read with pypdf (and Pillow)
// in the Python interpreter named by PDF_GEOMETRY_PYTHON. Unset means skip.
export const pdfPython = process.env.PDF_GEOMETRY_PYTHON || null;
export const geometryChecks = canPublish && Boolean(pdfPython);

const reported = new Set();
// Say once per suite which checks did not run and what they need.
export function skipped(checks = "PDF text checks") {
    const geometry = /geometry/i.test(checks);
    const needs = [
        !canPublish && "Asciidoctor PDF (set ASCIIDOCTOR_PDF or install it in target/pdf-gems)",
        !geometry && !canReadPdfText && "Poppler's pdftotext (set PDFTOTEXT or add it to PATH)",
        geometry && !pdfPython && "Python with pypdf and Pillow (set PDF_GEOMETRY_PYTHON)",
    ].filter(Boolean).join(" and ");
    const message = `Skipped ${checks}: needs ${needs}.`;
    if (!reported.has(message)) {
        reported.add(message);
        console.log(message);
    }
}

export function extractPdfText(pdf, options = ["-layout"]) {
    const directory = mkdtempSync(join(tmpdir(), "asciidoc-pdf-text-"));
    const source = join(directory, "preview.pdf");
    const text = join(directory, "text.txt");
    try {
        // Using files avoids Poppler waiting on its standard input during a long browser run.
        writeFileSync(source, pdf);
        execFileSync(pdftotext, [...options, source, text], {
            timeout: 30000,
        });
        return readFileSync(text, "utf8");
    } finally {
        rmSync(directory, { recursive: true, force: true });
    }
}

// Print a suite's success line. When PDF checks were skipped, say so, because
// the line also describes the published PDF.
export function passed(message) {
    console.log(reported.size ? `${message} (PDF checks skipped, as listed above.)` : message);
}
