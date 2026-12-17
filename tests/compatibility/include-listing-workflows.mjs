import { projectService } from "./project-service.mjs";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { extractPdfText } from "./pdf-text.mjs";

const { chromium } = await import(
  process.env.PLAYWRIGHT_MODULE
    ? pathToFileURL(resolve(process.env.PLAYWRIGHT_MODULE)).href
    : "playwright"
);
const project = await mkdtemp(join(tmpdir(), "asciidoc-include-listing-"));
const owner = "chapters/manual.adoc";
const mixed = process.argv.includes("--mixed");
const ambiguous = process.argv.includes("--ambiguous");
const repeated = process.argv.includes("--repeated");
const literal = process.argv.includes("--literal");
const inserting = process.argv.includes("--insert");
const program = process.argv.includes("--program");
const filename = program ? "pump.rs" : "Pump excerpt.txt";
const target = `topics/${filename}`;
const language = program ? "rust" : "text";
const beforeText = "Check the original pump setting.";
const afterText = "Check the updated pump setting.";
const sourceLine = (text) =>
  program ? `const PUMP_SETTING: &str = "${text}";` : text;
const delimiter = literal ? "...." : "----";
const ending = "\r\n";
const wrapperBefore = program
  ? 'const WRAPPER: &str = "Keep the authored wrapper line.";'
  : "Keep the authored wrapper line.";
const wrapperAfter = program
  ? 'const FINISH: &str = "Keep the authored final line.";'
  : "Keep the authored final line.";
const reference = program
  ? `link:../topics/${filename}[role=include]`
  : `link:pass:c[../topics/${filename}][role=include]`;
const precedingCode = [wrapperBefore, ...(repeated ? [reference] : []), ""];
const listingBody = (included) =>
  mixed ? [...precedingCode, included, "", wrapperAfter].join("\n") : included;
const imported = [
  "= Workshop manual",
  ":topics: ../topics",
  ...(ambiguous ? [":listing-word: transformed"] : []),
  "",
  "Read this before starting.",
  "",
  ".Pump example",
  ...(ambiguous
    ? [`[source,${language},subs="+attributes"]`]
    : literal
      ? []
      : [`[source,${language}]`]),
  delimiter,
  ...(ambiguous
    ? ["Check the {listing-word} sample."]
    : mixed
      ? precedingCode
      : []),
  `include::{topics}/${filename}[tag = before,custom="unchanged value"] \t`,
  ...(mixed ? ["", wrapperAfter] : []),
  delimiter,
  "",
  "Keep this after the listing.",
  "",
].join(ending);
const blank = [
  "= Workshop manual",
  ":topics: ../topics",
  "",
  "Read this before starting.",
  "",
  "Keep this after the listing.",
  "",
].join(ending);
const original = inserting ? blank : imported;
const expected = inserting
  ? blank.replace(
      "Keep this after the listing.",
      [
        ...(literal ? [] : [`[source,${language}]`]),
        delimiter,
        `include::../topics/${filename}[tags=after]`,
        delimiter,
        "",
        "Keep this after the listing.",
      ].join(ending),
    )
  : imported.replace("tag = before", "tag = after");
const snippet = [
  "// tag::before[]",
  sourceLine(beforeText),
  "// end::before[]",
  "",
  "// tag::after[]",
  sourceLine(afterText),
  "// end::after[]",
  "",
].join(ending);
const pathFor = (filename) => join(project, filename);
const canvas = (page) => page.frameLocator(".preview > iframe");
let server;
let browser;
try {
  await mkdir(pathFor("chapters"));
  await mkdir(pathFor("topics"));
  await writeFile(pathFor(owner), original);
  await writeFile(pathFor(target), snippet);
  server = spawn(projectService, [
    "--project-root",
    project,
    "--document",
    owner,
    "--dist",
    resolve(process.env.EDITOR_DIST ?? "dist"),
    "--port",
    "0",
    "--asciidoctor-pdf",
    process.env.ASCIIDOCTOR_PDF ?? "asciidoctor-pdf",
    "--edit-project-files",
  ]);
  const url = await serverUrl(server);
  browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL ?? "chrome",
  });
  const page = await browser.newPage();
  await guardProjectSource(page.context());
  await page.route(/^https?:\/\//, (route) =>
    new URL(route.request().url()).origin === url.origin
      ? route.continue()
      : route.abort(),
  );
  const code = canvas(page).locator(
    literal ? ".literalblock pre" : ".listingblock pre",
  );
  const marked = mixed
    ? code.locator("span[data-edit-include]")
    : code.and(canvas(page).locator("[data-edit-include]"));
  const form = page.getByRole("form", { name: "Edit include", exact: true });
  const hidden = async () =>
    assert.equal(await page.locator("textarea.source").isVisible(), false);
  const save = async (text) => {
    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/api/project-file" &&
          response.request().method() === "PUT",
      ),
      page
        .getByRole("button", { name: "Save to project", exact: true })
        .click(),
    ]);
    assert.equal(
      response.status(),
      200,
      response.ok() ? "" : await response.text(),
    );
    assert.equal(response.request().postDataJSON().document, owner);
    await page
      .getByRole("status")
      .getByText("No unsaved changes", { exact: true })
      .waitFor();
    assert.equal(await readFile(pathFor(owner), "utf8"), text);
    assert.equal(await readFile(pathFor(target), "utf8"), snippet);
    await hidden();
  };
  const publish = async (updated) => {
    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/api/pdf-preview" &&
          response.request().method() === "POST",
      ),
      page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert.equal(
      response.status(),
      200,
      response.ok() ? "" : await response.text(),
    );
    const printed = extractPdfText(await response.body());
    assert.match(printed, /Read this before starting/);
    assert.match(printed, /Keep this after the listing/);
    assert.equal(printed.includes(afterText), updated);
    assert.equal(printed.includes(beforeText), !updated);
    if (mixed) {
      assert.match(printed, /Keep the authored wrapper line/);
      assert.match(printed, /Keep the authored final line/);
      if (repeated) assert.match(printed, /role=include/);
    }
    if (ambiguous) assert.match(printed, /Check the transformed sample/);
    await page
      .getByRole("button", { name: "Back to editor", exact: true })
      .click();
  };
  const editable = new URL(url.href);
  editable.searchParams.set("from", owner);
  editable.searchParams.set("include", "manual.adoc");
  await page.goto(editable.href);
  if (inserting) {
    const insert = page.getByRole("form", {
      name: "Insert include",
      exact: true,
    });
    const display = insert.getByRole("combobox", {
      name: "Display included content as",
      exact: true,
    });
    const open = async () => {
      await canvas(page)
        .getByText("Read this before starting.", { exact: true })
        .click();
      await chooseCommand(page, "insert", "Include file…");
      await display.waitFor({ timeout: 5000 });
    };
    await open();
    await display.selectOption(literal ? "literal" : "source");
    await page.keyboard.press("Escape");
    await insert.waitFor({ state: "hidden" });
    assert.equal(await readFile(pathFor(owner), "utf8"), original);
    await open();
    await insert
      .getByRole("button", { name: "Choose project file", exact: true })
      .click();
    await insert
      .getByRole("button", { name: "Open topics", exact: true })
      .click();
    await insert
      .getByRole("button", { name: `Choose ${filename}`, exact: true })
      .click({ timeout: 5000 });
    await insert
      .getByLabel("Tag or region", { exact: true })
      .selectOption("after");
    await insert
      .getByRole("button", { name: "Add tag rule", exact: true })
      .click();
    await display.selectOption(literal ? "literal" : "source");
    if (!literal)
      await insert.getByLabel("Code language", { exact: true }).fill(language);
    await insert
      .getByRole("button", { name: "Insert include", exact: true })
      .click();
    await insert.waitFor({ state: "hidden" });
    await marked.waitFor();
    await save(expected);
    await page
      .getByRole("button", { name: "Show included references", exact: true, pressed: true })
      .click();
    await code.filter({ hasText: afterText }).waitFor();
    assert.equal((await code.innerText()).trim(), sourceLine(afterText));
    if (program)
      assert.equal(
        await code.evaluate((node) => node.isContentEditable),
        false,
      );
    await publish(true);
    await page
      .getByRole("button", { name: "Show included references", exact: true, pressed: false })
      .click();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    await save(original);
    assert.equal(await code.count(), 0);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    await save(expected);
    await page.reload();
    await marked.press("Alt+Enter");
    await form
      .getByRole("button", { name: "Remove Include after", exact: true })
      .waitFor();
    if (program)
      assert.equal(
        await form
          .getByRole("link", { name: "Open included file", exact: true })
          .count(),
        0,
      );
    await hidden();
    console.log(
      `Source-hidden creation of a ${literal ? "literal" : "source"} listing from a project file passed placement, tag choice, exact CRLF, Escape, Undo/Redo/reopen, and pinned PDF.`,
    );
  } else if (ambiguous) {
    await code.waitFor();
    assert.equal(await canvas(page).locator("[data-edit-include]").count(), 0);
    assert.match(await code.innerText(), /Check the transformed sample/);
    await publish(false);
    assert.equal(await readFile(pathFor(owner), "utf8"), original);
    await hidden();
    console.log(
      "Transformed listing retains its rendered code and published excerpt when exact visual mapping is unavailable.",
    );
  } else {
    await code.waitFor();
    await marked.waitFor({ timeout: 5000 });
    if (mixed) {
      assert.equal((await code.innerText()).trim(), listingBody(reference));
      const directiveLine =
        original
          .split(ending)
          .findIndex((line) => line.startsWith("include::")) + 1;
      assert.equal(
        await marked.getAttribute("data-edit-include"),
        String(directiveLine),
      );
      await publish(false);
      await marked.waitFor();
    } else {
      assert.equal((await marked.innerText()).trim(), `../topics/${filename}`);
    }
    const geometry = () =>
      code.evaluate((node) => ({
        height: node.getBoundingClientRect().height,
        width: node.getBoundingClientRect().width,
        lines: node.innerText.split("\n").length,
      }));
    const originalGeometry = await geometry();
    await marked.hover();
    await canvas(page)
      .getByRole("button", { name: "Edit include", exact: true })
      .click();
    await form.waitFor();
    if (mixed) assert.deepEqual(await geometry(), originalGeometry);
    await page.keyboard.press("Escape");
    await form.waitFor({ state: "hidden" });
    assert.equal(await readFile(pathFor(owner), "utf8"), original);
    await marked.press("Alt+Enter");
    if (mixed) {
      await form.getByLabel("File path or URL", { exact: true }).waitFor();
      await page.keyboard.press("Escape");
      await form.waitFor({ state: "hidden" });
      assert.equal(
        await marked.evaluate(
          (node) => node.ownerDocument.activeElement === node,
        ),
        true,
      );
      await page.keyboard.press("Alt+Enter");
    }
    await form
      .getByRole("button", { name: "Remove Include before", exact: true })
      .click();
    await form
      .getByLabel("Tag or region", { exact: true })
      .selectOption("after");
    await form
      .getByRole("button", { name: "Add tag rule", exact: true })
      .click();
    await form
      .getByRole("button", { name: "Apply include changes", exact: true })
      .click();
    await form.waitFor({ state: "hidden" });
    await save(expected);
    await page
      .getByRole("button", { name: "Show included references", exact: true, pressed: true })
      .click();
    await code.filter({ hasText: afterText }).waitFor();
    assert.equal(
      (await code.innerText()).trim(),
      listingBody(sourceLine(afterText)),
    );
    await publish(true);
    await page
      .getByRole("button", { name: "Show included references", exact: true, pressed: false })
      .click();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    await save(original);
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    await save(expected);
    await page.reload();
    await marked.waitFor();
    await marked.press("Alt+Enter");
    await form
      .getByRole("button", { name: "Remove Include after", exact: true })
      .waitFor();
    await hidden();
    console.log(
      `Source-hidden ${mixed ? "mixed " : ""}${literal ? "literal" : "source"} listing Include verified rollover, keyboard, exact owner-only save, Undo/Redo/reopen, and pinned PDF.`,
    );
  }
} finally {
  await browser?.close();
  if (server && server.exitCode === null && server.signalCode === null) {
    const exited = once(server, "exit");
    server.kill();
    await exited;
  }
  await rm(project, { recursive: true, force: true });
}

function serverUrl(process) {
  return new Promise((resolve, reject) => {
    let output = "";
    process.stdout.on("data", (chunk) => {
      output += chunk;
      const url = output.match(/http:\/\/127\.0\.0\.1:\d+\//);
      if (url) resolve(new URL(url[0]));
    });
    process.stderr.on("data", (chunk) => {
      output += chunk;
    });
    process.once("error", reject);
    process.once("exit", (code) =>
      reject(new Error(`Publisher stopped (${code})\n${output}`)),
    );
  });
}
