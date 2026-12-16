import {execFileSync} from "node:child_process";
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";

export function extractPdfText(pdf, options = ["-layout"]) {
    const directory = mkdtempSync(join(tmpdir(), "asciidoc-pdf-text-"));
    const source = join(directory, "preview.pdf");
    const text = join(directory, "text.txt");
    try {
        // Using files avoids Poppler waiting on its standard input during a long browser run.
        writeFileSync(source, pdf);
        execFileSync(process.env.PDFTOTEXT ?? "pdftotext", [...options, source, text], {
            timeout: 30000,
        });
        return readFileSync(text, "utf8");
    } finally {
        rmSync(directory, { recursive: true, force: true });
    }
}
