import { projectService, editorDist, publisherArgs } from "./project-service.mjs";
import { chooseCommand, guardProjectSource } from "./editor-workflow.mjs";
import assert from "node:assert/strict";
import { extractPdfText, passed, pdfChecks, skipped } from "./pdf-text.mjs";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import {
  mkdtemp,
  mkdir,
  readFile,
  readdir,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

// On macOS End scrolls the viewport and leaves the insertion point in place.
const lineEnd = process.platform === "darwin" ? "Meta+ArrowRight" : "End";
const playwrightModule = process.env.PLAYWRIGHT_MODULE;
const mathProfile = process.argv.includes("--math");
const fontTaskProfile = process.argv.includes("--font-tasks");
const { chromium } = await import(
  playwrightModule
    ? pathToFileURL(resolve(playwrightModule)).href
    : "playwright"
);
const project = await mkdtemp(join(tmpdir(), "asciidoc-project-editor-"));
const document = "chapters/manual.adoc";
const topic = "topics/night shift.adoc";
const nestedTopic = "common/checklist.adoc";
const appendixTopic = "common/records.adoc";
const appendix =
  "// tag::published[]\r\n== *Inspection* records  \r\n\r\nKeep this record.\r\n\r\n// end::published[]\r\n";
const editedAppendix = appendix.replace(
  "*Inspection* records",
  "*Inspection* records and logs",
);
const includedListing =
  "[source,text,role=detail]\r\n----\r\n  read <gauge>\n  print status\r\n----\r\n\r\n";
const includedParagraph =
  "*Read the gauge.* +\r\nRecord the indicated value.  \r\n\r\n";
const nested =
  'Read the label.\r\n\r\n// tag::checklist[]\r\n[discrete#valve-setup]\r\n===== Valve setup  \r\n\r\n* Prepare the *label* now  \r\n** Recheck the serial\r\n* Observe the seal\r\n  after installing it.  \r\n+\r\nRetain the existing list attachment.\r\n* Verify the coating. +\r\n  Recheck thickness.  \r\n\r\n// Separate the interactive checklist.\r\n\r\n[%interactive]\r\n*  [*]  Confirm the switch.  \r\n+\r\nKeep the switch record.\r\n\r\n// Separate the plain checklist.\r\n\r\n* [ ] Record the gauge.\r\n\r\n// Keep the numbered procedure separate from the checklist.\r\n\r\n[start=3]\r\n3.   Sign the log  \r\n\r\n[cols="1,1",options="header"]\r\n|===\r\n|Check |Result\r\n|Seal condition    |ID noted  \r\n|===\r\n\r\n' +
  includedListing +
  includedParagraph +
  "// end::checklist[]\r\n";
const manual = `= Manual\r\n:sectnums:\r\n${fontTaskProfile ? ":icons: font\r\n" : ""}:appendix-caption: Supplement\r\n:topic-dir: ../topics\r\n\r\nParent text.\r\n\r\n== Operations\r\n\r\ninclude::{topic-dir}/night shift.adoc[tag=procedure,leveloffset=+1]\r\n\r\ninclude::{topic-dir}/night shift.adoc[lines=5]\r\n\r\ninclude::../common/checklist.adoc[tag=checklist]\r\n\r\n[appendix#first-records]\r\ninclude::../common/records.adoc[tag=published]\r\n\r\n[appendix#second-records]\r\ninclude::../common/records.adoc[tag=published]\r\n`;
const original =
  "// tag::procedure[]\r\n== Night shift\r\n\r\n// The topic owner maintains this checklist.\r\nFollow the checklist.\r\n\r\ninclude::../common/checklist.adoc[]\r\n\r\n// end::procedure[]\r\n\r\nTopic owner notes.\r\n";
const updated = original.replace(
  "Follow the checklist.",
  "Follow the checklist. Confirm the lock.",
);
const composedTopic = updated.replace(
  "Confirm the lock.",
  "Confirm the lock. Record the time.",
);
const composedNested = nested
  .replace(
    "Record the indicated value.",
    "Record the indicated value. +\r\n Before leaving.",
  )
  .replace(
    "Read the label.",
    "Read the label.\r\n\r\nConfirm the serial number.",
  )
  .replace("Valve setup", "Valve setup checklist")
  .replace("Prepare the *label* now", "Prepare the *label* now and seal")
  .replace("Recheck the serial", "Recheck the serial number")
  .replace(
    "* Prepare the *label* now and seal",
    "* Inspect the mounting bracket.\r\n* Prepare the *label* now and seal",
  )
  .replace("after installing it.", "after installing it. Record torque.")
  .replace("Recheck thickness.", "Recheck thickness. +\r\n Confirm the result.")
  .replace(
    "[*]  Confirm the switch.",
    "[ ]  Confirm the switch. Log the result.",
  )
  .replace("[ ] Record the gauge.", "[x] Record the gauge. Note the reading.")
  .replace("Sign the log", "Sign the log and close the valve")
  .replace("|Result", "|Result recorded")
  .replace("|Seal condition", "|Seal condition checked")
  .replace("|ID noted", "|ID noted \\| inspected")
  .replace("read <gauge>", "read <gauge>\n safely");

let server;
let browser;
try {
  await mkdir(join(project, "chapters"));
  await mkdir(join(project, "topics"));
  await mkdir(join(project, "common"));
  await writeFile(join(project, document), manual);
  await writeFile(join(project, topic), original);
  await writeFile(join(project, nestedTopic), nested);
  await writeFile(join(project, appendixTopic), appendix);

  server = spawn(projectService,
    [
      "--project-root",
      project,
      "--document",
      document,
      "--dist",
      editorDist,
      "--port",
      "0",
      ...publisherArgs,
      "--edit-project-files",
      ...(mathProfile
        ? [
            "--require",
            "asciidoctor-mathematical",
            "--attribute",
            "mathematical-format=svg",
          ]
        : []),
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  const url = await serverUrl(server);
  browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL ?? "chrome",
  });
  const context = await browser.newContext({ serviceWorkers: "block" });
  await guardProjectSource(context);
  await context.route(/^https?:\/\//, (route) =>
    new URL(route.request().url()).origin === url.origin
      ? route.continue()
      : route.abort(),
  );
  await keepsFocusWhileOpeningAnotherDraft(context, url);
  const parent = await context.newPage();
  parent.on("pageerror", (error) =>
    console.error("Document error", error.message),
  );
  parent.setDefaultTimeout(7500);
  await parent.goto(url.href);
  await canvas(parent)
    .getByRole("heading", { name: "Manual", exact: true })
    .waitFor();
  await append(parent, "Parent text.", " Parent draft.");
  await canvas(parent)
    .locator("a[data-edit-include]")
    .first()
    .press("Alt+Enter");
  const form = parent.getByRole("form", { name: "Edit include", exact: true });
  const openTopic = form.getByRole("link", {
    name: "Open included file",
    exact: true,
  });
  // Simulate a competing writer in an independent window. Ordinary navigation
  // reuses an existing file in this workspace, so it cannot make a stale copy.
  const staleChild = await context.newPage();
  await staleChild.goto(new URL(await openTopic.getAttribute("href"), parent.url()).href);
  await openTopic.click();
  const child = parent;
  for (const page of [child, staleChild]) {
    await canvas(page)
      .getByRole("heading", { name: "Night shift", exact: true })
      .waitFor();
    await page.getByRole("status").getByText(topic, { exact: true }).waitFor();
    await sourceHidden(page);
  }

  await append(child, "Follow the checklist.", " Confirm the lock.");
  await saveProject(child, 200);
  assert.equal(await readFile(join(project, topic), "utf8"), updated);
  assert.equal(await readFile(join(project, document), "utf8"), manual);

  await child.getByRole("button", {name: "Undo (ctrl+Z)", exact: true }).click();
  await canvas(child)
    .getByText("Follow the checklist.", { exact: true })
    .waitFor();
  await saveProject(child, 200);
  assert.equal(await readFile(join(project, topic), "utf8"), original);
  await child.getByRole("button", {name: "Redo (ctrl+shift+Z)", exact: true }).click();
  await saveProject(child, 200);
  assert.equal(await readFile(join(project, topic), "utf8"), updated);

  await append(staleChild, "Follow the checklist.", " Old draft.");
  await saveProject(staleChild, 409);
  await staleChild
    .getByRole("status")
    .getByText(/changed on disk/)
    .waitFor();
  await canvas(staleChild)
    .getByText("Follow the checklist. Old draft.", { exact: true })
    .waitFor();
  assert.equal(await readFile(join(project, topic), "utf8"), updated);

  await child.bringToFront();
  const reloaded = child.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === "/api/project" &&
      response.request().method() === "GET",
  );
  await child.locator(".document-tabs [aria-selected=true] + .close-tab").click();
  await openTopic.click();
  const openedFile = await reloaded;
  assert.equal(
    openedFile.status(),
    200,
    openedFile.ok() ? "" : await openedFile.text(),
  );
  assert.equal((await openedFile.json()).source, updated);
  await canvas(child)
    .getByText("Follow the checklist. Confirm the lock.", { exact: true })
    .waitFor();
  await sourceHidden(child);
  await child.locator(".document-tabs [aria-selected=true] + .close-tab").click();
  await staleChild.close();
  await parent.bringToFront();
  await form.getByRole("button", { name: "Cancel", exact: true }).click();
  await canvas(parent)
    .getByText("Parent text. Parent draft.", { exact: true })
    .waitFor();
  await sourceHidden(parent);

  await parent
    .getByRole("button", { name: "Show included references", exact: true, pressed: true })
    .click();
  await canvas(parent)
    .getByRole("heading", { level: 3, name: /Night shift/ })
    .waitFor();
  const body = canvas(parent).locator(
    `div.paragraph > p[data-included-text=${JSON.stringify(topic)}]`,
  );
  const nestedBody = canvas(parent)
    .locator(
      `div.paragraph > p[data-included-text=${JSON.stringify(nestedTopic)}]`,
    )
    .filter({ hasText: /^(Read the label\.|Confirm the serial number\.)/ });
  await body.first().waitFor();
  await body.nth(1).waitFor();
  await nestedBody.waitFor();
  assert.equal(await body.count(), 2);
  assert.equal(
    await canvas(parent)
      .getByText("Topic owner notes.", { exact: true })
      .count(),
    0,
  );
  // History follows the sequence of edits, even with the caret in
  // another owner's content. Saving remains an explicit, per-file action.
  const undo = () =>
    parent.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
  const redo = () =>
    parent.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
  const rootLabel = "Parent text. Parent draft.";
  const childLabel = "Follow the checklist. Confirm the lock.";
  const rootText = canvas(parent).getByText(rootLabel, { exact: true });
  const edit = async (target, suffix) => {
    await target.focus();
    await parent.keyboard.press(lineEnd);
    await parent.keyboard.insertText(suffix);
  };
  await edit(body.nth(1), " Child.");
  await edit(rootText, " Root.");
  await canvas(parent)
    .getByText(rootLabel + " Root.", { exact: true })
    .waitFor();
  await edit(nestedBody, " Nested.");
  await nestedBody.filter({ hasText: "Read the label. Nested." }).waitFor();
  await body.first().focus();
  await parent.keyboard.press("ControlOrMeta+z");
  await nestedBody.filter({ hasText: /^Read the label\.$/ }).waitFor();
  assert.equal(await nestedBody.textContent(), "Read the label.");
  assert.equal(await body.first().textContent(), childLabel + " Child.");
  await undo();
  await rootText.waitFor();
  await undo();
  await body
    .nth(1)
    .filter({ hasText: /lock\.$/ })
    .waitFor();
  assert.deepEqual(await body.allTextContents(), [childLabel, childLabel]);
  await redo();
  await body
    .nth(1)
    .filter({ hasText: /Child\.$/ })
    .waitFor();
  await redo();
  await canvas(parent)
    .getByText(rootLabel + " Root.", { exact: true })
    .waitFor();
  await redo();
  await nestedBody.filter({ hasText: "Read the label. Nested." }).waitFor();
  assert.equal(await nestedBody.textContent(), "Read the label. Nested.");
  assert.equal(await body.nth(1).textContent(), childLabel + " Child.");
  await canvas(parent)
    .getByText(rootLabel + " Root.", { exact: true })
    .waitFor();
  await undo();
  await nestedBody.filter({ hasText: /^Read the label\.$/ }).waitFor();
  await undo();
  await rootText.waitFor();
  await undo();
  await body
    .nth(1)
    .filter({ hasText: /lock\.$/ })
    .waitFor();
  await rootText.waitFor();
  assert.deepEqual(await body.allTextContents(), [childLabel, childLabel]);
  assert.equal(await nestedBody.textContent(), "Read the label.");
  await sourceHidden(parent);
  assert.equal(await readFile(join(project, document), "utf8"), manual);
  assert.equal(await readFile(join(project, topic), "utf8"), updated);
  assert.equal(await readFile(join(project, nestedTopic), "utf8"), nested);
  console.log(
    "Source-hidden Undo and Redo crossed the main document and two included files.",
  );
  const appendixHeadings = canvas(parent).locator(
    "h2:is(#first-records, #second-records)",
  );
  await editComposedAppendix(parent, appendixHeadings);
  await body.first().click();
  await parent.keyboard.press(lineEnd);
  await parent.keyboard.insertText(" Record the time.");
  assert.deepEqual(await body.allTextContents(), [
    "Follow the checklist. Confirm the lock. Record the time.",
    "Follow the checklist. Confirm the lock. Record the time.",
  ]);
  await parent.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await body.allTextContents(), [
    "Follow the checklist. Confirm the lock.",
    "Follow the checklist. Confirm the lock.",
  ]);
  await parent.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await body.allTextContents(), [
    "Follow the checklist. Confirm the lock. Record the time.",
    "Follow the checklist. Confirm the lock. Record the time.",
  ]);
  await nestedBody.focus();
  assert.equal(
    await nestedBody.evaluate(
      (paragraph) => paragraph.ownerDocument.activeElement === paragraph,
    ),
    true,
  );
  await placeCaretAfter(nestedBody, "Read the label.");
  await parent.keyboard.insertText(" Confirm the serial number.");
  await nestedBody.evaluate((paragraph) => {
    const document = paragraph.ownerDocument;
    const walker = document.createTreeWalker(paragraph, NodeFilter.SHOW_TEXT);
    let offset = "Read the label. ".length;
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (offset > node.length) {
        offset -= node.length;
        continue;
      }
      const range = document.createRange();
      range.setStart(node, offset);
      range.collapse(true);
      const selection = document.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      return;
    }
    throw new Error("Could not place the caret in the composed paragraph");
  });
  await parent.keyboard.press("Enter");
  await nestedBody.nth(1).waitFor();
  const splitText = ["Read the label.", "Confirm the serial number."];
  assert.deepEqual(await nestedBody.allTextContents(), splitText);
  assert.equal(
    await nestedBody
      .nth(1)
      .evaluate(
        (paragraph) => paragraph.ownerDocument.activeElement === paragraph,
      ),
    true,
  );
  await parent.keyboard.press("ControlOrMeta+z");
  await nestedBody.nth(1).waitFor({ state: "hidden" });
  assert.deepEqual(await nestedBody.allTextContents(), [
    "Read the label. Confirm the serial number.",
  ]);
  await parent.keyboard.press("ControlOrMeta+Shift+z");
  await nestedBody.nth(1).waitFor();
  assert.deepEqual(await nestedBody.allTextContents(), splitText);
  await parent.keyboard.press("Backspace");
  await nestedBody.nth(1).waitFor({ state: "hidden" });
  assert.deepEqual(await nestedBody.allTextContents(), [
    "Read the label. Confirm the serial number.",
  ]);
  await parent.keyboard.press("ControlOrMeta+z");
  await nestedBody.nth(1).waitFor();
  assert.deepEqual(await nestedBody.allTextContents(), splitText);
  const wrappedParagraphs = canvas(parent)
    .locator(".paragraph > p")
    .filter({ hasText: /^Read the gauge\./ });
  await editComposedWrappedCopies(
    parent,
    wrappedParagraphs,
    "Record the indicated value.",
    " Before leaving.",
    1,
  );
  await editComposedParagraphBoundary(parent, wrappedParagraphs);
  await editComposedHardBreak(
    parent,
    wrappedParagraphs,
    "Record the indicated value.",
  );
  await editComposedCopies(
    parent,
    canvas(parent).getByRole("heading", { name: /^Valve setup/ }),
    "Valve setup",
    " checklist",
  );
  await editComposedCopies(
    parent,
    canvas(parent)
      .locator("li > p")
      .filter({ hasText: /^Prepare the label/ }),
    "Prepare the label now",
    " and seal",
  );
  await editComposedCopies(
    parent,
    canvas(parent)
      .locator("li > p")
      .filter({ hasText: /^Recheck the serial/ }),
    "Recheck the serial",
    " number",
    1,
  );
  await insertComposedListItem(parent);
  await editComposedWrappedCopies(
    parent,
    canvas(parent)
      .locator("li > p")
      .filter({ hasText: /^Observe the seal/ }),
    "after installing it.",
    " Record torque.",
    0,
  );
  await editComposedWrappedCopies(
    parent,
    canvas(parent)
      .locator("li > p")
      .filter({ hasText: /^Verify the coating/ }),
    "Recheck thickness.",
    " Confirm the result.",
    1,
  );
  await editComposedHardBreak(
    parent,
    canvas(parent)
      .locator("li > p")
      .filter({ hasText: /^Verify the coating/ }),
    "Recheck thickness.",
  );
  const switchItems = canvas(parent)
    .locator("li > p")
    .filter({ hasText: "Confirm the switch." });
  const switchControls = switchItems.getByRole("checkbox");
  await toggleComposedCopies(
    parent,
    switchControls,
    true,
    "Confirm the switch.",
    "click",
  );
  const switchLabels = await editComposedTaskLabels(
    parent,
    switchItems,
    "Confirm the switch.",
    " Log the result.",
    false,
    1,
  );
  await switchControls.nth(1).press("Space");
  assert.deepEqual(await checkboxStates(switchControls), [true, true]);
  await parent.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await checkboxStates(switchControls), [false, false]);
  assert.deepEqual(await switchLabels.allTextContents(), [
    "Confirm the switch. Log the result.",
    "Confirm the switch. Log the result.",
  ]);
  await parent.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await switchLabels.allTextContents(), [
    "Confirm the switch.",
    "Confirm the switch.",
  ]);
  await parent.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await switchLabels.allTextContents(), [
    "Confirm the switch. Log the result.",
    "Confirm the switch. Log the result.",
  ]);
  const gaugeItems = canvas(parent)
    .locator("li > p")
    .filter({ hasText: "Record the gauge." });
  const gaugeControls = gaugeItems.getByRole("checkbox");
  await toggleComposedCopies(
    parent,
    gaugeControls,
    false,
    "Record the gauge.",
    "Space",
  );
  if (fontTaskProfile) {
    assert.deepEqual(
      await gaugeControls.evaluateAll((elements) =>
        elements.map(
          (checkbox) =>
            checkbox.getBoundingClientRect().width > 0 &&
            (checkbox.textContent.trim() === "✓" ||
              Boolean(checkbox.querySelector(".fa-check-square-o"))),
        ),
      ),
      [true, true],
    );
  }
  const gaugeLabels = await editComposedTaskLabels(
    parent,
    gaugeItems,
    "Record the gauge.",
    " Note the reading.",
    true,
    0,
  );
  await editComposedCopies(
    parent,
    canvas(parent)
      .locator("ol > li > p")
      .filter({ hasText: /^Sign the log/ }),
    "Sign the log",
    " and close the valve",
  );
  await editComposedCopies(
    parent,
    canvas(parent)
      .locator("thead th")
      .filter({ hasText: /^Result/ }),
    "Result",
    " recorded",
  );
  await editComposedCopies(
    parent,
    canvas(parent)
      .locator("tbody td > p")
      .filter({ hasText: /^Seal condition/ }),
    "Seal condition",
    " checked",
  );
  await editComposedCopies(
    parent,
    canvas(parent)
      .locator("tbody td > p")
      .filter({ hasText: /^ID noted/ }),
    "ID noted",
    " | inspected",
    1,
  );
  const codeCopies = canvas(parent)
    .locator(".listingblock pre")
    .filter({ hasText: "read <gauge>" });
  await editComposedWrappedCopies(
    parent,
    codeCopies,
    "read <gauge>",
    " safely",
    1,
  );
  await editComposedListingBreak(parent, codeCopies);
  assert.equal(await readFile(join(project, topic), "utf8"), updated);
  assert.equal(await readFile(join(project, nestedTopic), "utf8"), nested);
  assert.equal(await readFile(join(project, appendixTopic), "utf8"), appendix);
  const writes = [topic, nestedTopic, appendixTopic].map((owner) =>
    parent.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/project-file" &&
        response.request().method() === "PUT" &&
        response.request().postDataJSON().document === owner,
    ),
  );
  await parent
    .getByRole("button", { name: "Save included edits", exact: true })
    .click();
  for (const response of await Promise.all(writes))
    assert.equal(response.status(), 200);
  assert.equal(await readFile(join(project, topic), "utf8"), composedTopic);
  assert.equal(
    await readFile(join(project, nestedTopic), "utf8"),
    composedNested,
  );
  assert.equal(
    await readFile(join(project, appendixTopic), "utf8"),
    editedAppendix,
  );
  assert.equal(await readFile(join(project, document), "utf8"), manual);
  await parent
    .getByRole("button", { name: "Show included references", exact: true, pressed: false })
    .click();
  await canvas(parent).locator("a[data-edit-include]").first().waitFor();
  await parent
    .getByRole("button", { name: "Show included references", exact: true, pressed: true })
    .click();
  await nestedBody.filter({ hasText: "Confirm the serial number." }).waitFor();
  assert.equal(
    await canvas(parent)
      .getByRole("heading", { name: "Valve setup checklist", exact: true })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .getByText("Prepare the label now and seal", { exact: true })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .getByText("Recheck the serial number", { exact: true })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .getByText("Inspect the mounting bracket.", { exact: true })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .locator("li > p")
      .filter({ hasText: "after installing it. Record torque." })
      .count(),
    2,
  );
  const reopenedBreaks = canvas(parent)
    .locator("li > p")
    .filter({ hasText: /^Verify the coating/ })
    .filter({ hasText: "Confirm the result." });
  assert.deepEqual(
    await reopenedBreaks.evaluateAll((items) =>
      items.map((item) => item.querySelectorAll("br").length),
    ),
    [2, 2],
  );
  assert.deepEqual(
    await wrappedParagraphs
      .filter({ hasText: "Before leaving." })
      .evaluateAll((items) =>
        items.map((item) => item.querySelectorAll("br").length),
      ),
    [2, 2],
  );
  assert.equal(
    await canvas(parent)
      .getByText("Retain the existing list attachment.", { exact: true })
      .count(),
    2,
  );
  assert.deepEqual(await checkboxStates(switchControls), [false, false]);
  assert.deepEqual(await checkboxStates(gaugeControls), [true, true]);
  assert.deepEqual(await switchLabels.allTextContents(), [
    "Confirm the switch. Log the result.",
    "Confirm the switch. Log the result.",
  ]);
  assert.deepEqual(await gaugeLabels.allTextContents(), [
    "Record the gauge. Note the reading.",
    "Record the gauge. Note the reading.",
  ]);
  assert.equal(
    await canvas(parent)
      .getByText("Keep the switch record.", { exact: true })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .getByText("Sign the log and close the valve", { exact: true })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .getByRole("columnheader", { name: "Result recorded" })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .getByRole("cell", { name: "Seal condition checked" })
      .count(),
    2,
  );
  assert.equal(
    await canvas(parent)
      .getByRole("cell", { name: "ID noted | inspected" })
      .count(),
    2,
  );
  assert.deepEqual(await codeCopies.allTextContents(), [
    "  read <gauge>\n safely\n  print status",
    "  read <gauge>\n safely\n  print status",
  ]);
  assert.deepEqual(await appendixHeadings.allTextContents(), [
    "Supplement A: Inspection records and logs",
    "Supplement B: Inspection records and logs",
  ]);
  await sourceHidden(parent);

  const parentParagraph = canvas(parent).getByText(
    "Parent text. Parent draft.",
    { exact: true },
  );
  await parentParagraph.click();
  await parent.keyboard.press(lineEnd);
  for (let index = 0; index < "draft.".length; index++)
    await parent.keyboard.press("Shift+ArrowLeft");
  await parent.getByTitle("Insert a link", { exact: true }).click();
  const linkForm = parent.locator("form.link-panel");
  const destination = linkForm.getByLabel("Destination in this document", {
    exact: true,
  });
  const includedTarget = destination
    .locator("option")
    .filter({ hasText: /Night shift$/ });
  await includedTarget.waitFor({ state: "attached" });
  const fragment = await includedTarget.getAttribute("value");
  assert(fragment?.startsWith("#"));
  await destination.selectOption(fragment);
  await linkForm
    .getByRole("button", { name: "Insert link", exact: true })
    .click();
  assert.equal(
    await canvas(parent)
      .getByRole("link", { name: "draft.", exact: true })
      .getAttribute("href"),
    fragment,
  );

  if (pdfChecks) {
    const pdfResponse = parent.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/pdf-preview" &&
        response.request().method() === "POST",
    );
    await parent
      .getByRole("button", { name: "PDF preview", exact: true })
      .click();
    const pdf = await pdfResponse;
    assert.equal(pdf.status(), 200, pdf.ok() ? "" : await pdf.text());
    const text = extractPdfText(await pdf.body());
    assert.match(text, /1\.1\. Night shift/);
    assert.match(
      text,
      /Follow the checklist\. Confirm the lock\. Record the time\./,
    );
    assert.match(text, /Read the label\.\s+Confirm the serial number\./);
    assert.match(text, /Valve setup checklist/);
    assert.match(text, /Prepare the label now and seal/);
    assert.match(text, /Recheck the serial number/);
    assert.equal(
      [
        ...text.matchAll(
          /Inspect the mounting bracket\.\s+.*Prepare the label now and seal/g,
        ),
      ].length,
      2,
    );
    assert.equal(
      [
        ...text.matchAll(
          /Observe the seal\s+after installing it\. Record torque\./g,
        ),
      ].length,
      2,
    );
    assert.equal(
      [
        ...text.matchAll(
          /Verify the coating\.\s+(?:\d+\s*\f\s*)?Recheck thickness\.[ \t]*\r?\n\s*Confirm the result\./g,
        ),
      ].length,
      2,
    );
    assert.equal(
      [...text.matchAll(/Retain the existing list attachment\./g)].length,
      2,
    );
    assert.equal(
      [...text.matchAll(/☐\s+Confirm the switch\. Log the result\./g)].length,
      2,
    );
    assert.equal(
      [...text.matchAll(/☑\s+Record the gauge\. Note the reading\./g)].length,
      2,
    );
    assert.equal([...text.matchAll(/Keep the switch record\./g)].length, 2);
    assert.match(text, /Sign the log and close the valve/);
    assert.match(text, /Result recorded/);
    assert.match(text, /Seal condition checked/);
    assert.match(text, /ID noted \| inspected/);
    assert.equal([...text.matchAll(/read <gauge>\s*\n\s*safely/g)].length, 2);
    assert.equal(
      [
        ...text.matchAll(
          /Read the gauge\.[ \t]*\r?\n\s*Record the indicated value\.[ \t]*\r?\n\s*Before leaving\./g,
        ),
      ].length,
      2,
    );
    assert.match(text, /Supplement A: Inspection records and logs/);
    assert.match(text, /Supplement B: Inspection records and logs/);
    assert.match(text, /Parent text\. Parent draft\./);
    assert.doesNotMatch(text, /Topic owner notes\./);
    if (process.env.PDF_GEOMETRY_PYTHON) {
      const publishedTargets = execFileSync(
        process.env.PDF_GEOMETRY_PYTHON,
        [
          "-c",
          `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
named = pdf.named_destinations
links = [link.get_object().get('/Dest') for page in pdf.pages for link in page.get('/Annots', [])]
print(json.dumps({'links': [name for name in links if isinstance(name, str) and name in named], 'destinations': list(named)}))`,
        ],
        { input: await pdf.body(), encoding: "utf8" },
      );
      const { links, destinations } = JSON.parse(publishedTargets);
      assert(
        links.includes(fragment.slice(1)),
        "the link must reach the included heading in PDF",
      );
      assert(
        destinations.includes("first-records") &&
          destinations.includes("second-records"),
        "both explicitly anchored appendix projections must retain distinct PDF destinations",
      );
    }
  } else skipped();
  assert.equal(await readFile(join(project, document), "utf8"), manual);
  if (pdfChecks) {
    await parent
      .getByRole("button", { name: "Back to editor", exact: true })
      .click();
  }
  await convertHeadingBesideInclude(parent, project);
  passed(
    "Managed include authoring passed with Source hidden, including save, undo, redo, conflict, reopen, and tagged PDF output.",
  );
  if (mathProfile) {
    await browser.close();
    browser = undefined;
    execFileSync(
      process.execPath,
      [
        "tests/compatibility/run.mjs",
        new URL("?math-canvas", url).href,
        "--strict",
        "--case=author-inline-equation-and-edit-neighboring-prose",
        "--case=build-and-revise-equations-without-typing-notation",
        "--case=typeset-inline-and-displayed-equations-in-rich-text",
        "--case=retain-readable-math-and-ignore-a-stale-graphic",
      ],
      { env: { ...process.env, VERIFY_MATH_PDF: "1" }, stdio: "inherit" },
    );
    assert.deepEqual(await readdir(join(project, "chapters")), ["manual.adoc"]);
  }
} finally {
  await browser?.close();
  if (
    server &&
    server.exitCode === null &&
    server.signalCode === null &&
    server.pid
  ) {
    const stopped = once(server, "exit");
    server.kill();
    await stopped;
  }
  await rm(project, { recursive: true, force: true });
}

async function convertHeadingBesideInclude(page, projectRoot) {
  const heading = "Maintenance plan";
  const source = `= ${heading}\r\n\r\n[[inspection]]\r\nSafety checks\r\n-------------\r\n\r\nRead <<inspection,the checks>>.\r\n\r\ninclude::../common/records.adoc[tag=published,leveloffset=+1]\r\n`;
  const converted = source.replace(
    "Safety checks\r\n-------------\r\n",
    "== Safety checks\r\n",
  );
  const unchangedInclude = await readFile(join(projectRoot, appendixTopic));
  const file = page.locator('.asciidoc-editor:not([hidden]) input[accept=".adoc,.asciidoc,.asc,.txt"]');
  await file.setInputFiles({
    name: "legacy-with-includes.adoc",
    mimeType: "text/plain",
    buffer: Buffer.from(source),
  });
  await canvas(page)
    .getByRole("heading", { name: heading, exact: true })
    .waitFor();
  await sourceHidden(page);
  const saveDraft = async () => {
    const [download] = await Promise.all([
      page.waitForEvent("download"),
      page.getByRole("button", { name: "Download a copy", exact: true }).click(),
    ]);
    const chunks = [];
    for await (const chunk of await download.createReadStream())
      chunks.push(chunk);
    return Buffer.concat(chunks).toString();
  };
  const publish = async () => {
    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/api/pdf-preview" &&
          response.request().method() === "POST",
        { timeout: 90000 },
      ),
      page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert.equal(
      response.status(),
      200,
      response.ok() ? "" : await response.text(),
    );
    const bytes = await response.body();
    await page
      .getByRole("button", { name: "Back to editor", exact: true })
      .click();
    return bytes;
  };
  const originalPdf = pdfChecks ? await publish() : null;
  if (originalPdf) assert.match(extractPdfText(originalPdf), /Inspection records and logs/);
  else skipped();
  await chooseCommand(page, "document", "Document settings");
  const convert = page.getByRole("button", {
    name: "Convert headings",
    exact: true,
  });
  await convert.waitFor({ timeout: 12000 });
  await convert.click();
  await canvas(page)
    .getByRole("heading", { level: 2, name: "Safety checks", exact: true })
    .waitFor();
  assert.equal(await saveDraft(), converted);
  if (originalPdf) {
    assert.deepEqual(
      extractPdfText(await publish()),
      extractPdfText(originalPdf),
    );
  }
  await page.getByRole("button", { name: "Undo (ctrl+Z)", exact: true }).click();
  assert.equal(await saveDraft(), source);
  await file.setInputFiles({
    name: "converted-heading-with-includes.adoc",
    mimeType: "text/plain",
    buffer: Buffer.from(converted),
  });
  const section = canvas(page).getByRole("heading", {
    level: 2,
    name: "Safety checks",
    exact: true,
  });
  await section.waitFor();
  await section.focus();
  await placeCaretAfter(section, "Safety checks");
  await page.keyboard.insertText(" and preparation");
  assert.equal(
    await saveDraft(),
    converted.replace("== Safety checks", "== Safety checks and preparation"),
  );
  if (originalPdf) {
    const revisedPdf = extractPdfText(await publish());
    assert.match(revisedPdf, /Safety checks and preparation/);
    assert.match(revisedPdf, /Inspection records and logs/);
  }
  assert.deepEqual(
    await readFile(join(projectRoot, appendixTopic)),
    unchangedInclude,
  );
  await sourceHidden(page);
}

async function editComposedCopies(page, copies, before, add, position = 0) {
  assert.deepEqual(await copies.allTextContents(), [before, before]);
  const selected = copies.nth(position);
  await selected.focus();
  assert.equal(
    await selected.evaluate((element) => element.isContentEditable),
    true,
    `the composed ${before} projection must be writable in Rich text`,
  );
  assert.equal(
    await selected.evaluate(
      (element) => element.ownerDocument.activeElement === element,
    ),
    true,
  );
  await selected.evaluate((element) => {
    const document = element.ownerDocument;
    const range = document.createRange();
    range.selectNodeContents(element);
    range.collapse(false);
    document.getSelection().removeAllRanges();
    document.getSelection().addRange(range);
  });
  await page.keyboard.insertText(add);
  assert.deepEqual(await copies.allTextContents(), [
    before + add,
    before + add,
  ]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await copies.allTextContents(), [before, before]);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await copies.allTextContents(), [
    before + add,
    before + add,
  ]);
}

async function editComposedWrappedCopies(
  page,
  copies,
  continuation,
  addition,
  position,
) {
  const before = await copies.allTextContents();
  assert.equal(before.length, 2);
  const selected = copies.nth(position);
  await selected.focus();
  assert.equal(
    await selected.evaluate((element) => element.isContentEditable),
    true,
    `the included item with “${continuation}” must be writable in Rich text`,
  );
  assert.equal(
    await selected.evaluate(
      (element) => element.ownerDocument.activeElement === element,
    ),
    true,
  );
  await placeCaretAfter(selected, continuation);
  await page.keyboard.insertText(addition);
  const after = before.map((text) =>
    text.replace(continuation, continuation + addition),
  );
  assert.deepEqual(await copies.allTextContents(), after);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await copies.allTextContents(), before);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await copies.allTextContents(), after);
}

async function placeCaretAfter(target, fragment) {
  await target.evaluate((element, fragment) => {
    const document = element.ownerDocument;
    const text = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    while (text.nextNode()) {
      const node = text.currentNode;
      const offset = node.textContent.indexOf(fragment);
      if (offset >= 0) {
        const range = document.createRange();
        range.setStart(node, offset + fragment.length);
        range.collapse(true);
        document.getSelection().removeAllRanges();
        document.getSelection().addRange(range);
        return;
      }
    }
    throw new Error(`Could not place the caret after ${fragment}`);
  }, fragment);
}

async function insertComposedListItem(page) {
  const parents = canvas(page)
    .locator("li > p")
    .filter({ hasText: /^Prepare the label/ });
  const labels = canvas(page).locator("li > p");
  const placeholders = labels.filter({ hasText: /^New item$/ });
  const additions = labels.filter({
    hasText: /^Inspect the mounting bracket\.$/,
  });
  await parents.nth(1).focus();
  await placeCaretAfter(parents.nth(1), " now and seal");
  await page.keyboard.press("Enter");
  assert.equal(await placeholders.count(), 2);
  assert.equal(
    await placeholders.nth(1).evaluate((element) => {
      const document = element.ownerDocument;
      return (
        document.activeElement === element &&
        document.getSelection().toString() === "New item"
      );
    }),
    true,
  );
  await page.keyboard.insertText("Inspect the mounting bracket.");
  assert.equal(await additions.count(), 2);
  for (const added of await additions.all()) {
    const surrounding = await added.evaluate((element) => {
      const item = element.parentElement;
      return [
        item.previousElementSibling.querySelector("li").textContent.trim(),
        item.nextElementSibling.querySelector("p").textContent.trim(),
      ];
    });
    assert.match(surrounding[0], /Recheck the serial number/);
    assert.match(surrounding[1], /^Observe the seal/);
  }
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await placeholders.count(), 2);
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await placeholders.count(), 0);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.equal(await placeholders.count(), 2);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.equal(await additions.count(), 2);

  const geometry = () =>
    additions.evaluateAll((items) =>
      items.map((item) => {
        const { x, y, width, height } = item.getBoundingClientRect();
        return [x, y, width, height];
      }),
    );
  await additions.nth(1).hover();
  const before = await geometry();
  const trash = canvas(page).getByRole("button", {
    name: "Delete list item",
    exact: true,
  });
  await trash.waitFor({ timeout: 3000 });
  await trash.hover();
  assert.deepEqual(await geometry(), before);
  await trash.click();
  assert.equal(await additions.count(), 0);
  assert.match(
    await canvas(page).locator(":focus").textContent(),
    /^Observe the seal/,
  );
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await additions.count(), 2);
  await page.keyboard.press("Alt+Shift+Enter");
  assert.equal(await additions.count(), 0);
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await additions.count(), 2);

  const organizer = page.getByRole("toolbar", {
    name: "This block",
    exact: true,
  });
  await organizer
    .getByRole("button", { name: "Insert item before", exact: true })
    .click();
  assert.equal(await placeholders.count(), 2);
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await placeholders.count(), 0);
  await organizer
    .getByRole("button", { name: "Insert item after", exact: true })
    .click();
  assert.equal(await placeholders.count(), 2);
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await placeholders.count(), 0);

  const nextItem = () =>
    additions.evaluateAll((items) =>
      items.map((element) =>
        element.parentElement.nextElementSibling
          .querySelector(":scope > p")
          .textContent.trim(),
      ),
    );
  const beforeParent = [
    "Prepare the label now and seal",
    "Prepare the label now and seal",
  ];
  await organizer
    .getByRole("button", { name: "Move item up", exact: true })
    .click();
  assert.deepEqual(await nextItem(), beforeParent);
  await page.keyboard.press("ControlOrMeta+z");
  assert(
    (await nextItem()).every((label) => label.startsWith("Observe the seal")),
  );
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await nextItem(), beforeParent);
  await organizer
    .getByRole("button", { name: "Move item down", exact: true })
    .click();
  assert(
    (await nextItem()).every((label) => label.startsWith("Observe the seal")),
  );
  await organizer
    .getByRole("button", { name: "Move item up", exact: true })
    .click();
  assert.deepEqual(await nextItem(), beforeParent);
}

async function editComposedParagraphBoundary(page, copies) {
  const introduced = canvas(page)
    .locator(".paragraph > p")
    .filter({ hasText: /^Before leaving\.$/ });
  const chosen = copies.nth(1);
  await chosen.focus();
  await placeCaretAfter(chosen, "Record the indicated value.");
  await page.keyboard.press("Enter");
  assert.equal(await introduced.count(), 2);
  assert.equal(
    await introduced
      .nth(1)
      .evaluate((element) => element.ownerDocument.activeElement === element),
    true,
  );
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await introduced.count(), 0);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.equal(await introduced.count(), 2);
  await page.keyboard.press("Backspace");
  assert.equal(await introduced.count(), 0);
  assert.equal(
    await copies
      .filter({ hasText: "Record the indicated value. Before leaving." })
      .count(),
    2,
  );
}

async function editComposedHardBreak(page, copies, afterText) {
  const chosen = copies.nth(1);
  const lines = () =>
    copies.evaluateAll((items) =>
      items.map((item) => item.querySelectorAll("br").length),
    );
  assert.deepEqual(await lines(), [1, 1]);
  await chosen.focus();
  await placeCaretAfter(chosen, afterText);
  await page.keyboard.press("Shift+Enter");
  assert.deepEqual(await lines(), [2, 2]);
  assert.equal(
    await chosen.evaluate((element) => {
      const document = element.ownerDocument;
      const selection = document.getSelection();
      const prefix = document.createRange();
      prefix.selectNodeContents(element);
      prefix.setEnd(selection.focusNode, selection.focusOffset);
      return prefix.cloneContents().querySelectorAll("br").length;
    }),
    2,
  );
  await page.keyboard.press("Backspace");
  assert.deepEqual(await lines(), [1, 1]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await lines(), [2, 2]);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await lines(), [1, 1]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await lines(), [2, 2]);
  await placeCaretAfter(chosen, afterText);
  await page.keyboard.press("Delete");
  assert.deepEqual(await lines(), [1, 1]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await lines(), [2, 2]);
}

async function editComposedListingBreak(page, copies) {
  const before = "  read <gauge> safely\n  print status";
  const split = "  read <gauge>\n safely\n  print status";
  const chosen = copies.nth(1);
  const listingText = () =>
    copies.evaluateAll((listings) =>
      listings.map((listing) => {
        const clone = listing.cloneNode(true);
        const marker = clone.querySelector("[data-included-code-ending]");
        if (marker)
          marker.textContent = marker.textContent.replace("\u200B", "");
        return clone.textContent;
      }),
    );
  await chosen.focus();
  await placeCaretAfter(chosen, "read <gauge>");
  await page.keyboard.press("Shift+Enter");
  assert.deepEqual(await copies.allTextContents(), [split, split]);
  assert.equal(
    await chosen.evaluate((element) => {
      const document = element.ownerDocument;
      const selection = document.getSelection();
      const range = document.createRange();
      range.selectNodeContents(element);
      range.setEnd(selection.focusNode, selection.focusOffset);
      return range.toString();
    }),
    "  read <gauge>\n",
  );
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await copies.allTextContents(), [before, before]);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await copies.allTextContents(), [split, split]);
  await page.keyboard.press("Backspace");
  assert.deepEqual(await copies.allTextContents(), [before, before]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await copies.allTextContents(), [split, split]);
  await placeCaretAfter(chosen, "read <gauge>");
  await page.keyboard.press("Delete");
  assert.deepEqual(await copies.allTextContents(), [before, before]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await copies.allTextContents(), [split, split]);
  await placeCaretAfter(chosen, "print status");
  await page.keyboard.press("Enter");
  assert.deepEqual(await listingText(), [split + "\n", split + "\n"]);
  await page.keyboard.insertText("  print result");
  assert.deepEqual(await listingText(), [
    split + "\n  print result",
    split + "\n  print result",
  ]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await listingText(), [split + "\n", split + "\n"]);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await copies.allTextContents(), [split, split]);
}

async function checkboxStates(controls) {
  return Promise.all(
    (await controls.all()).map((control) => control.isChecked()),
  );
}

async function editComposedTaskLabels(
  page,
  items,
  before,
  addition,
  checked,
  position,
) {
  const labels = items.locator("[data-included-task-label]");
  assert.deepEqual(
    await labels.allTextContents(),
    [before, before],
    "both included task labels must expose an editable surface",
  );
  const controls = items.getByRole("checkbox");
  const selected = labels.nth(position);
  await selected.evaluate((element) =>
    element.scrollIntoView({ block: "center", behavior: "instant" }),
  );
  await selected.click({ force: true });
  assert.equal(
    await selected.evaluate(
      (element) =>
        element.isContentEditable &&
        element.ownerDocument.activeElement === element,
    ),
    true,
  );
  await selected.evaluate((element) => {
    const document = element.ownerDocument;
    const caret = document.createRange();
    caret.selectNodeContents(element);
    caret.collapse(false);
    document.getSelection().removeAllRanges();
    document.getSelection().addRange(caret);
  });
  await page.keyboard.type(addition);
  const after = before + addition;
  assert.deepEqual(await labels.allTextContents(), [after, after]);
  assert.deepEqual(await checkboxStates(controls), [checked, checked]);
  assert.deepEqual(
    await controls.evaluateAll((inputs) =>
      inputs.map((input) => input.getAttribute("aria-label")),
    ),
    [after, after],
  );
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await labels.allTextContents(), [before, before]);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await labels.allTextContents(), [after, after]);
  assert.equal(
    await selected.evaluate(
      (element) => element.ownerDocument.activeElement === element,
    ),
    true,
  );
  return labels;
}

async function toggleComposedCopies(page, controls, before, label, action) {
  assert.deepEqual(await checkboxStates(controls), [before, before]);
  const selected = controls.nth(1);
  await selected.evaluate((element) =>
    element.scrollIntoView({ block: "center", behavior: "instant" }),
  );
  if (action === "click") {
    await selected.click();
  } else {
    await selected.focus();
    await page.keyboard.press(action);
  }
  assert.deepEqual(await checkboxStates(controls), [!before, !before]);
  assert.equal(await selected.getAttribute("aria-label"), label);
  assert.equal(
    await selected.evaluate(
      (element) => element === element.ownerDocument.activeElement,
    ),
    true,
  );
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await checkboxStates(controls), [before, before]);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await checkboxStates(controls), [!before, !before]);
}

async function editComposedAppendix(page, headings) {
  const before = [
    "Supplement A: Inspection records",
    "Supplement B: Inspection records",
  ];
  assert.deepEqual(await headings.allTextContents(), before);
  await sourceHidden(page);
  const second = headings.nth(1);
  await second.evaluate((heading) =>
    heading.scrollIntoView({ block: "center", behavior: "instant" }),
  );
  await second.click({ force: true });
  assert.equal(
    await second.evaluate((heading) => heading.isContentEditable),
    true,
    "the captioned composed appendix must be writable in Rich text",
  );
  assert.equal(
    await second.evaluate(
      (heading) => heading.ownerDocument.activeElement === heading,
    ),
    true,
  );
  const captions = headings.locator("[data-edit-heading-prefix]");
  assert.deepEqual(await captions.allTextContents(), [
    "Supplement A: ",
    "Supplement B: ",
  ]);
  assert.deepEqual(
    await captions.evaluateAll((elements) =>
      elements.map((item) => item.contentEditable),
    ),
    ["false", "false"],
  );
  await page.keyboard.press(lineEnd);
  await page.keyboard.insertText(" and logs");
  const after = before.map((title) => title + " and logs");
  assert.deepEqual(await headings.allTextContents(), after);
  await page.keyboard.press("ControlOrMeta+z");
  assert.deepEqual(await headings.allTextContents(), before);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.deepEqual(await headings.allTextContents(), after);
  assert.deepEqual(await captions.allTextContents(), [
    "Supplement A: ",
    "Supplement B: ",
  ]);
}

function serverUrl(process) {
  return new Promise((resolve, reject) => {
    let output = "";
    let errors = "";
    process.stdout.on("data", (chunk) => {
      output += chunk;
      const url = output.match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0];
      if (url) resolve(new URL(url));
    });
    process.stderr.on("data", (chunk) => {
      errors += chunk;
    });
    process.once("error", reject);
    process.once("exit", (code) =>
      reject(new Error(`Project service exited (${code}): ${errors}`)),
    );
  });
}

function canvas(page) {
  return page.frameLocator(".asciidoc-editor:not([hidden]) .preview iframe");
}

async function keepsFocusWhileOpeningAnotherDraft(context, url) {
  const page = await context.newPage();
  let release, includeStarted;
  const included = new Promise((resolve) => {
    includeStarted = resolve;
  });
  const delay = new Promise((resolve) => {
    release = resolve;
  });
  const includeRequest = (url) =>
    url.pathname === "/api/project" && url.searchParams.has("include");
  await page.route(includeRequest, async (route) => {
    includeStarted();
    await delay;
    await route.continue();
  });
  try {
    await page.goto(url.href);
    await page
      .getByRole("button", { name: "Show included references", exact: true, pressed: true })
      .click();
    await included;
    await page
      .locator('input[accept=".adoc,.asciidoc,.asc,.txt"]')
      .setInputFiles({
        name: "independent-draft.adoc",
        mimeType: "text/plain",
        buffer: Buffer.from("= Independent draft\n\nDraft text.\n"),
      });
    await canvas(page)
      .getByRole("heading", { name: "Independent draft", exact: true })
      .waitFor();
    const paragraph = canvas(page).getByText("Draft text.", { exact: true });
    await paragraph.click();
    await page.keyboard.press(lineEnd);
    const response = page.waitForResponse((response) =>
      includeRequest(new URL(response.url())),
    );
    release();
    await (await response).finished();
    await page.evaluate(
      () =>
        new Promise((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(resolve)),
        ),
    );
    assert(
      await paragraph.evaluate(
        (element) => element.ownerDocument.activeElement === element,
      ),
      "An include response from the previous project draft moved the caret",
    );
    await page.keyboard.insertText(" Still here.");
    await canvas(page)
      .getByText("Draft text. Still here.", { exact: true })
      .waitFor();
    await sourceHidden(page);
    await page.close();
  } finally {
    release();
  }
}

async function sourceHidden(page) {
  assert.equal(
    await page.locator("textarea.source:visible").count() > 0,
    false,
    "Source should stay hidden",
  );
}

async function append(page, before, suffix) {
  await sourceHidden(page);
  const paragraph = canvas(page).getByText(before, { exact: true });
  await paragraph.click();
  await page.keyboard.press(lineEnd);
  await page.keyboard.insertText(suffix);
  await canvas(page)
    .getByText(before + suffix, { exact: true })
    .waitFor();
}

async function saveProject(page, code) {
  await sourceHidden(page);
  const [saved] = await Promise.all([
    page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/project-file" &&
        response.request().method() === "PUT",
    ),
    page.getByRole("button", { name: "Save to project", exact: true }).click(),
  ]);
  assert.equal(saved.status(), code, saved.ok() ? "" : await saved.text());
  if (code === 200) {
    await page
      .getByRole("status")
      .getByText("No unsaved changes", { exact: true })
      .waitFor();
  }
}
