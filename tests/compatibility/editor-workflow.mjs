import {setTimeout as delay} from "node:timers/promises";

// Exercise the disclosure and the command as a writer would, with the
// current selection in the canvas. Scope names shared with dialog buttons.
export async function openCommandMenu(page, group) {
    const menu = page.locator(`.toolbar:visible details.command-menu[data-command-menu="${group}"]`);
    await menu.locator(":scope > summary").click();
    await menu.and(page.locator("details[open]")).waitFor({ state: "visible" });
    return menu;
}

export async function chooseCommand(page, group, command) {
    const menu = await openCommandMenu(page, group);
    const action = typeof command === "string"
        ? menu.getByRole("button", { name: command, exact: true })
        : menu.getByTitle(command.title, { exact: true });
    await action.click();
    await menu.and(page.locator("details[open]")).waitFor({ state: "detached" });
}

// A page that names no document shows the start screen. Open a single file
// there, as a writer does with **Open file…**. `text` may be a string or a
// Buffer, so a test can open exact bytes. Pass `label` on a Swedish page.
export async function openFromStart(page, {name = "untitled.adoc", text = "", label = "Open file…"} = {}) {
    const open = page.getByRole("button", {name: label, exact: true});
    await open.waitFor();
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), open.click()]);
    await chooser.setFiles({name, mimeType: "text/plain", buffer: Buffer.isBuffer(text) ? text : Buffer.from(text)});
    // The start screen leaves once the document has its tab.
    await page.locator("#start-screen").waitFor({state: "detached"});
    await page.locator(".asciidoc-editor:not([hidden])").waitFor();
}

const recentSaves = new WeakMap();

// Chrome can suppress bursts of downloads even when each click reaches the
// Save button. Pace long sequences without retrying a dropped export.
export async function downloadDraft(page) {
    const times = recentSaves.get(page) ?? [];
    recentSaves.set(page, times);
    if (times.length === 9) {
        const wait = times.shift() + 1200 - performance.now();
        if (wait > 0) await delay(wait);
    }
    const [download] = await Promise.all([
        page.waitForEvent("download", {timeout: 6000}),
        page.getByRole("button", {name: /^(Save \.adoc|Download a copy)$/}).click(),
    ]);
    times.push(performance.now());
    return download;
}

export async function watchSource(page) {
    // Check the whole journey, including dialogs and preview transitions.
    // Programmatic updates of the hidden textarea's value are expected.
    // Any actual visit to Source would invalidate a visual authoring test.
    const violations = [];
    page.on("console", message => {
        if (message.text().startsWith("Source workflow violation/")) violations.push(message.text());
    });
    await page.addInitScript(guardSource);
    await page.evaluate(guardSource);
    return violations;
}

function guardSource() {
    if (window !== window.top) return;
    const report = event => console.error("Source workflow violation/" + event);
    for (const event of ["focus", "beforeinput", "input"]) {
        document.addEventListener(event, e => {
            if (e.target.matches?.("textarea.source")) report(event);
        }, true);
    }
    // Observe the ancestor chain, including removal or replacement on a
    // document switch, without forcing a layout for every canvas keystroke.
    const watch = () => {
        guard.disconnect();
        const sources = document.querySelectorAll("textarea.source");
        if (!sources.length) guard.observe(document, {childList: true, subtree: true});
        for (const source of sources) {
            for (let node = source; node; node = node.parentElement) {
                guard.observe(node, {childList: true, attributes: true, attributeFilter: ["class", "style", "hidden"]});
            }
            if (source.checkVisibility({visibilityProperty: true})) report("visible");
        }
    };
    const guard = new MutationObserver(watch);
    watch();
}

// Project tests can open related documents in new tabs. Cover every tab
// and reload in the context before navigating to the editor.
export async function guardProjectSource(context) {
    context.on("console", message => {
        if (message.text().startsWith("Source workflow violation/")) {
            console.error(message.text(), message.page()?.url());
            process.exitCode = 1;
        }
    });
    await context.addInitScript(guardSource);
}
