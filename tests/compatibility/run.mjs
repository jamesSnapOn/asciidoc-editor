import assert from "node:assert/strict";
import { extractPdfText, canReadPdfText } from "./pdf-text.mjs";
import { skipSuite } from "./tools.mjs";
import { execFileSync } from "node:child_process";
import { readFile, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { chooseCommand, downloadDraft, openFromStart, watchSource } from "./editor-workflow.mjs";
import { pathToFileURL } from "node:url";
import { conditionalWorkflows } from "./conditional-workflows.mjs";
import { tagWorkflows } from "./tag-workflows.mjs";
import { commentWorkflows } from "./comment-workflows.mjs";
import { tableWorkflows } from "./table-workflows.mjs";
import { tablePaginationWorkflows } from "./table-pagination-workflows.mjs";
import { tablePasteWorkflows } from "./table-paste-workflows.mjs";
import { authorWorkflows } from "./author-workflows.mjs";
import { manualPageWorkflows } from "./manual-page-workflows.mjs";
import { legacyTitleWorkflows } from "./legacy-title-workflows.mjs";
import { publishingRunningWorkflows } from "./publishing-running-workflows.mjs";
import { artworkPlacementWorkflows } from "./artwork-placement-workflows.mjs";
import { literalSubstitutionWorkflows } from "./literal-substitution-workflows.mjs";
import { punctuationWorkflows } from "./punctuation-workflows.mjs";
import { figurePasteWorkflows } from "./figure-paste-workflows.mjs";
import { descriptionPasteWorkflows } from "./description-paste-workflows.mjs";
import { headingPasteWorkflows } from "./heading-paste-workflows.mjs";
import { styledDescriptionTermWorkflows } from "./styled-description-term-workflows.mjs";
import { passthroughVariantWorkflows } from "./passthrough-variant-workflows.mjs";
import { passthroughBlockWorkflows } from "./passthrough-block-workflows.mjs";
import { structuredCutWorkflows } from "./structured-cut-workflows.mjs";
import { quotedParagraphWorkflows } from "./quoted-paragraph-workflows.mjs";
import { markdownQuoteWorkflows } from "./markdown-quote-workflows.mjs";
import { quoteCreditWorkflows } from "./quote-credit-workflows.mjs";
import {desktopWriterWorkflows} from "./desktop-writer-workflows.mjs";
import { inlineEquationWorkflows } from "./inline-equation-workflows.mjs";
import { advancedLinkWorkflows } from "./advanced-link-workflows.mjs";
import { localLinkTargetWorkflows } from "./local-link-target-workflows.mjs";
import { sharedFootnoteTextWorkflows } from "./shared-footnote-text-workflows.mjs";
import { contentsActionsWorkflows } from "./contents-actions-workflows.mjs";
import { retargetBlockWorkflows } from "./retarget-block-workflows.mjs";
import { imageFramingWorkflows } from "./image-framing-workflows.mjs";
import { floatGroupWorkflows } from "./float-group-workflows.mjs";
import { hashHeadingWorkflows } from "./hash-heading-workflows.mjs";
import { imageMoveWorkflows } from "./image-move-workflows.mjs";
import { imageWidthInheritanceWorkflows } from "./image-width-inheritance-workflow.mjs";
import { namedStyleWorkflows } from "./named-style-workflows.mjs";
import { listSplitWorkflows } from "./list-split-workflows.mjs";
import { inlineStyleWorkflows } from "./inline-style-workflows.mjs";
import { bookSectionsWorkflows } from "./book-sections-workflows.mjs";
import { partIntroductionWorkflows } from "./part-introduction-workflows.mjs";
import { figureToInlineWorkflows, imageGeometry } from "./figure-to-inline-workflows.mjs";
import { mathCanvasWorkflows } from "./math-canvas-workflows.mjs";
import { svgFallbackWorkflows } from "./svg-fallback-workflows.mjs";
import { writerTemplateWorkflows } from "./writer-template-workflows.mjs";

const args = process.argv.slice(2);
const strict = args.includes("--strict");
const cases = args.filter((arg) => arg.startsWith("--case=")).map((arg) => arg.slice(7));
const selected = ({ id }) => !cases.length || cases.includes(id);
const url = new URL(args.find((arg) => !arg.startsWith("--")) ?? "http://127.0.0.1:8081/");
const playwrightModule = process.env.PLAYWRIGHT_MODULE;
const fixtures = JSON.parse(await readFile(new URL("cases.json", import.meta.url), "utf8"));
const channel = process.env.BROWSER_CHANNEL ?? "chrome";
const report = args.find(arg => arg.startsWith("--report="))?.slice(9);

const words = "Check the window";
const paragraph = `${words}.\n\nLeave this paragraph unchanged.\n`;
const testPng = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAGCAIAAABxZ0isAAAAEUlEQVR4nGMQ852EFTEMpAQAX2kt8fDq9f8AAAAASUVORK5CYII=";
const authoring = [
    { id: "create-bold", title: "Bold (ctrl+B)", preview: "strong, b", body: paragraph.replace(words, `*${words}*`) },
    { id: "create-italic", title: "Italic (ctrl+I)", preview: "em, i", body: paragraph.replace(words, `_${words}_`) },
    { id: "create-monospace", title: "Monospace (ctrl+E)", preview: "code", body: paragraph.replace(words, `\`${words}\``) },
    { id: "create-section", menu: "style", title: "Heading (== in AsciiDoc)", preview: "h2", body: `== ${paragraph}` },
    { id: "create-bullet", title: "Bulleted list", preview: ".ulist li", body: `* ${paragraph}` },
    { id: "create-numbered-item", title: "Numbered list", preview: ".olist li", body: `. ${paragraph}` },
    {
        id: "create-paragraph-link",
        title: "Insert a link",
        linkTarget: "https://example.invalid/window",
        preview: '.paragraph a[href="https://example.invalid/window"]',
        body: paragraph.replace(words, `https://example.invalid/window[${words}]`),
    },
    {
        id: "create-contents-entry",
        sectionTarget: "#window-check",
        attributes: ":toc:\n",
        originalBody: "== Start\n\nExisting content.\n",
        preview: '#toc a[href="#window-check"]',
        body: `== Start\n\nExisting content.\n\n[[window-check]]\n== ${words}\n`,
    },
    {
        id: "create-section-without-contents",
        sectionTarget: "",
        absence: "#toc",
        preview: "h2#_check_the_window",
        body: `${paragraph}\n== ${words}\n`,
    },
    {
        id: "unwrap-compound-quote",
        menu: "style",
        title: "Quote block",
        originalBody: `[quote]\n____\n${paragraph}____\n`,
        preview: "#content > .paragraph p",
        body: paragraph,
    },
];

const canvasChecks = [
    { id: "canvas-fidelity", run: auditCanvas },
    { id: "edit-the-formatted-default-introduction-and-its-authored-break", run: auditDefaultIntroduction },
    { id: "keep-mixed-line-endings-after-a-visual-edit", run: auditMixedLineEndings },
    { id: "keep-the-utf8-byte-order-mark", run: auditByteOrderMark },
    { id: "keyboard-fragment-link", run: auditKeyboardLink },
    { id: "hover-link-pencil", run: auditHoverLink },
    { id: "choose-a-heading-in-the-link-editor", run: auditChooseLinkHeading },
    { id: "rename-contents-destination-and-local-references", run: auditRenameContentsDestination },
    { id: "delete-section-and-retarget-incoming-links", run: auditDeleteReferencedSection },
    { id: "redirect-a-link-before-removing-a-figure", run: auditDeleteReferencedFigure },
    ...(url.searchParams.has("pdf-preview") && process.env.PDF_TABLE_TEMPLATE && process.env.PDF_SECOND_TEMPLATE && process.env.PDF_GEOMETRY_PYTHON
        ? [{ id: "publish-configured-contents-across-templates", run: auditPublishedContents }] : []),
    { id: "remove-inline-link", run: auditRemoveLink },
    { id: "new-document-template", run: auditNewDocument },
    { id: "nested-list-sibling", run: auditNestedListSibling },
    { id: "edit-authored-bullets", run: auditEditAuthoredBullets },
    { id: "split-projected-list-item", run: auditSplitProjectedListItem },
    { id: "delete-section", run: auditDeleteSection },
    { id: "insert-local-image", run: auditImageInsertion },
    { id: "edit-image-properties", run: auditImageProperties },
    { id: "cancel-image-properties", run: auditCancelImageProperties },
    { id: "format-media-properties", run: auditMediaProperties },
    { id: "choose-a-local-video-poster", run: auditMediaPosterFile },
    ...(url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON
        ? [{ id: "author-media-and-verify-published-links", run: auditPublishedMedia }] : []),
    { id: "format-svg-display", run: auditSvgDisplay },
    { id: "insert-image-after-header", run: auditImageAfterHeader },
    { id: "embed-large-jpeg", run: auditLargeImage },
    { id: "format-image-layout", run: auditImageLayout },
    { id: "choose-figure-print-width-units", run: auditPrintWidthUnits },
    ...(url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON
        ? [{ id: "reflow-a-captioned-figure-by-print-width", run: auditPrintWidthReflow }] : []),
    { id: "resize-figure-on-canvas", run: auditFigureResize },
    { id: "write-inline-elements-in-headings-and-cells", run: auditInlineElementsInHeadingsAndCells },
    { id: "set-figure-accessibility-and-caption-prefix", run: auditFigureMetadata },
    { id: "retarget-links-when-renaming-figure-anchor", run: auditFigureAnchor },
    { id: "insert-structured-blocks", run: auditBlockCatalog },
    { id: "author-and-format-collapsible-blocks", run: auditDisclosure },
    { id: "edit-the-body-of-an-imported-collapsible-paragraph", run: auditDisclosureParagraph },
    { id: "split-a-collapsible-paragraph-within-its-block", run: auditSplitDisclosure },
    { id: "continue-writing-inside-a-simple-disclosure", run: auditContinueDisclosure },
    { id: "insert-before-the-first-paragraph-inside-a-disclosure", run: auditPrependDisclosure },
    { id: "split-styled-text-inside-a-simple-disclosure", run: auditSplitStyledDisclosure },
    { id: "split-a-paragraph-with-the-caret-inside-italic-text", run: auditSplitStyleInParagraph },
    { id: "join-editable-paragraphs-using-backspace-and-delete", run: auditJoinProseWithKeyboard },
    { id: "edit-a-padded-soft-wrap-before-an-authored-hard-break", run: auditSoftPaddingBeforeHardBreak },
    { id: "edit-prose-around-escaped-attribute-references", run: auditEscapedAttributeProse },
    { id: "edit-padded-prose-with-unconstrained-code", run: auditPaddedUnconstrainedCode },
    { id: "edit-nested-inline-formatting-after-an-attached-comment", run: auditStyledTextAfterComment },
    { id: "edit-structured-blocks-following-line-comments", run: auditStructuredBlocksAfterComments },
    { id: "insert-literal-paragraph-text-without-creating-blocks", run: auditLiteralParagraphs },
    { id: "format-inline-styles", run: auditTextStyles },
    { id: "clear-inline-formatting", run: auditClearFormatting },
    { id: "clear-partial-formatting", run: auditClearPartialFormatting },
    { id: "clear-formatting-across-blocks", run: auditClearFormattingAcrossBlocks },
    { id: "extend-and-shrink-selection-with-shift-arrow", run: auditKeyboardSelectionAcrossBlocks },
    { id: "select-across-paragraphs-vertically", run: auditKeyboardSelectionVertically },
    { id: "format-paragraph-properties", run: auditParagraphProperties },
    { id: "move-section-subtree", run: auditMoveSection },
    { id: "duplicate-blocks-from-the-canvas", run: auditDuplicateBlocks },
    { id: "navigate-document-outline", run: auditOutline },
    { id: "format-discrete-heading", run: auditDiscreteHeading },
    { id: "create-a-book-part", run: auditBookPart },
    { id: "delete-page-break", run: auditDeletePageBreak },
    { id: "format-page-break-orientation", run: auditPageBreakStyle },
    ...(url.searchParams.has("pdf-preview") ? [
        { id: "insert-an-intentional-blank-page", run: auditBlankPageBreak },
        { id: "show-and-clear-publishing-warnings", run: auditPublishingWarnings },
        { id: "repair-an-inline-image-from-its-publishing-warning", run: auditInlineImageWarning },
        { id: "repair-page-artwork-from-its-publishing-warning", run: auditBackgroundWarning },
        { id: "repair-an-unresolved-local-cross-reference-from-preview", run: auditBrokenCrossReference },
        ...(process.env.PDF_TABLE_TEMPLATE && process.env.PDF_SECOND_TEMPLATE && process.env.PDF_GEOMETRY_PYTHON ? [
            { id: "switch-publishing-template-with-complete-metadata", run: auditSwitchTemplateMetadata },
        ] : []),
        ...(url.searchParams.has("column-break-profile") ? [
            { id: "move-text-to-the-next-published-column", run: auditColumnBreak },
        ] : []),
        ...(url.searchParams.has("rouge-profile") ? [
            { id: "choose-the-first-printed-source-line-number", run: auditSourceLineStart },
            { id: "choose-document-code-highlighting", run: auditDocumentCodeFormatting },
        ] : []),
        ...(url.searchParams.has("autofit-profile") ? [
            { id: "fit-verbatim-text-to-paper-width", run: auditVerbatimFit },
        ] : []),
        { id: "move-page-break-in-published-output", run: auditMovePublishedPageBreak },
        { id: "keep-compound-block-together-in-pdf", run: auditKeepTogether },
        { id: "check-automatic-pdf-reflow-after-edit", run: auditAutomaticReflow },
        ...(process.env.PDF_TABLE_TEMPLATE ? [{ id: "author-and-publish-a-blank-draft", run: auditBlankPublishingJourney }] : []),
    ] : []),
    { id: "format-document-layout", run: auditDocumentLayout },
    { id: "format-publishing-layout", run: auditPublishingLayout },
    { id: "format-table-properties", run: auditTableProperties },
    { id: "organize-list-items", run: auditListStructure },
    { id: "attach-content-to-list-item", run: auditListAttachments },
    { id: "remove-continued-note-and-listing-from-a-list-item", run: auditDeleteContinuedBlocks },
    { id: "edit-description-term", run: auditDescriptionTerm },
    { id: "format-description-layout", run: auditDescriptionLayout },
    { id: "author-inline-elements", run: auditInlineElements },
    { id: "author-bibliography-and-citations", run: auditBibliography },
    { id: "format-inline-image", run: auditInlineImage },
    { id: "format-block-properties", run: auditBlockProperties },
    { id: "set-block-substitutions", run: auditBlockSubstitutions },
    { id: "author-literal-text-and-symbols", run: auditLiteralTextAndSymbols },
    ...passthroughVariantWorkflows({open, preview, save, assertSaved, documentBytes, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...passthroughBlockWorkflows({open, preview, save, assertSaved, documentBytes,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    { id: "edit-mixed-indentation-literal-paragraph", run: auditMixedIndentLiteral },
    ...literalSubstitutionWorkflows({open, preview, save, assertSaved, documentBytes, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...punctuationWorkflows({open, preview, save, assertSaved, documentBytes, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    { id: "reuse-and-edit-named-footnote", run: auditNamedFootnote },
    ...sharedFootnoteTextWorkflows({open, preview, save, assertSaved, documentBytes, pdfLinkReport,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    ...(url.searchParams.has("pdf-preview") ? [{ id: "reorder-notes-and-publish-a-nested-index", run: auditNotesAndIndex }] : []),
    { id: "author-buttons-menus-and-icons", run: auditGuiReferences },
    { id: "manage-document-attributes", run: auditDocumentAttributes },
    { id: "author-block-condition", run: auditCondition },
    { id: "edit-inactive-condition", run: auditInactiveCondition },
    { id: "author-file-include", run: auditInclude },
    { id: "edit-adjacent-includes", run: auditAdjacentIncludes },
    { id: "edit-includes-after-comments-and-before-breaks", run: auditCommentedIncludes },
    { id: "find-and-replace", run: auditFindReplace },
    { id: "replace-in-selection", run: auditReplaceInSelection },
    { id: "restructure-table", run: auditTableStructure },
    { id: "format-and-span-table-cells", run: auditTableCells },
    { id: "reorder-table-columns", run: auditTableColumns },
    { id: "organize-compound-block", run: auditCompoundBlock },
    { id: "change-compound-block-style", run: auditContainerStyle },
    { id: "restyle-all-standard-admonitions", run: auditCompoundAdmonitions },
    { id: "paste-formatted-document", run: auditClipboard },
    ...headingPasteWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dispatchPaste,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    { id: "paste-a-quote-and-source-code", run: auditQuoteAndCodePaste },
    ...figurePasteWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dispatchPaste, testPng, pdfLinkReport,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    ...descriptionPasteWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dispatchPaste,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...styledDescriptionTermWorkflows({open, preview, save, assertSaved, documentBytes, selectText, pdfLinkReport,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined,
        publishedPdf: url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON ? publishedPdf : undefined}),
    { id: "copy-formatted-paragraphs-with-mouse", run: auditCopyAcrossParagraphs },
    { id: "cut-formatted-paragraphs-with-mouse", run: auditCutAcrossParagraphs },
    ...structuredCutWorkflows({open, preview, save, assertSaved, documentBytes, selectText, dragBetweenText, testPng,
        publishedPdf: url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON ? publishedPdf : undefined, pdfLinkReport}),
    { id: "format-list-numbering", run: auditListProperties },
    { id: "edit-quote-properties", run: auditQuoteProperties },
    ...quotedParagraphWorkflows({open, preview, save, assertSaved, documentBytes, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...markdownQuoteWorkflows({open, preview, save, assertSaved, documentBytes, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...quoteCreditWorkflows({open, preview, save, assertSaved, documentBytes, selectText, pdfLinkReport,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    { id: "edit-document-revision", run: auditDocumentRevision },
    { id: "edit-document-subtitle", run: auditSubtitle },
    { id: "edit-source-code-properties", run: auditCodeProperties },
    { id: "edit-code-callout-pairs", run: auditCallouts },
    { id: "author-displayed-equation", run: auditEquation },
    { id: "import-delimited-tables", run: auditTableImports },
    { id: "insert-explicit-list-item", run: auditExplicitListInsert },
    ...conditionalWorkflows({open, preview, save, documentBytes, assertSaved, dragBetweenText, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...tagWorkflows({open, preview, save, documentBytes, assertSaved, dragBetweenText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...tableWorkflows({open, pdfLinkReport, save, assertSaved, documentBytes, preview, selectText, pdfPreview: url.searchParams.has("pdf-preview")}),
    ...tablePaginationWorkflows({open, save, assertSaved, documentBytes, preview, pdfLinkReport,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    ...tablePasteWorkflows({open, save, assertSaved, documentBytes, preview, selectText, dispatchPaste}),
    ...authorWorkflows({open, save, assertSaved, preview}),
    ...manualPageWorkflows({open, save, assertSaved, preview,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...legacyTitleWorkflows({open, save, assertSaved, preview,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...inlineStyleWorkflows({open, save, assertSaved, documentBytes, preview, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...listSplitWorkflows({open, save, assertSaved, documentBytes, preview, selectText,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...bookSectionsWorkflows({dragBetweenText, open, save, assertSaved, documentBytes, preview,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...partIntroductionWorkflows({open, save, assertSaved, documentBytes, preview,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
    ...(url.searchParams.has("pdf-preview") ? [{ id: "number-book-parts-and-special-sections", run: auditBookNumbering }] : []),
    ...publishingRunningWorkflows({open, save, assertSaved, documentBytes, testPng, publishedPdf,
        pdfPreview: url.searchParams.has("pdf-preview")}),
    ...artworkPlacementWorkflows({open, preview, save, assertSaved, documentBytes, testPng, publishedPdf,
        enabled: url.searchParams.has("artwork-placement-profile")}),
    ...desktopWriterWorkflows({open, save, preview, assertSaved, documentBytes, testPng,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    ...inlineEquationWorkflows({open, preview, save, selectText, assertSaved, publishedPdf}),
    ...mathCanvasWorkflows({open, preview, save, assertSaved, documentBytes, publishedPdf,
        enabled: url.searchParams.has("math-canvas")}),
    ...advancedLinkWorkflows({open, save, assertSaved, documentBytes, preview, selectText, pdfLinkReport, testPng,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    ...localLinkTargetWorkflows({open, preview, save, assertSaved, documentBytes, selectText, testPng, pdfLinkReport,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined,
        publishedPdf: url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON ? publishedPdf : undefined}),
    ...contentsActionsWorkflows({open, save, assertSaved, documentBytes, preview, pdfLinkReport,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined,
        publishedPdf: url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON ? publishedPdf : undefined}),
    ...retargetBlockWorkflows({open, save, assertSaved, documentBytes, preview, testPng, pdfLinkReport,
        publishedPdf: url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON ? publishedPdf : undefined}),
    ...imageFramingWorkflows({open, save, assertSaved, documentBytes, preview, selectText, testPng, pdfLinkReport,
        publishedPdf: url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON ? publishedPdf : undefined}),
    ...floatGroupWorkflows({open, save, assertSaved, documentBytes, preview, testPng, dragBetweenText}),
    ...hashHeadingWorkflows({open, save, assertSaved, preview, selectText, pdfLinkReport,
        publishedPdf: url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON ? publishedPdf : undefined}),
    ...(url.searchParams.has("writer-templates") ? writerTemplateWorkflows({open, save, assertSaved, documentBytes, publishedPdf, preview}) : []),
    ...svgFallbackWorkflows({open, preview, save, assertSaved, documentBytes, testPng,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined,
        composed: url.searchParams.has("svg-fallback-profile")}),
    ...imageMoveWorkflows({open, save, assertSaved, documentBytes, preview, testPng,
        publishedPdf: url.searchParams.has("move-figure-pdf") ? publishedPdf : undefined}),
    ...figureToInlineWorkflows({open, preview, save, documentBytes, assertSaved, testPng,
        publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined,
        publishedPdf: url.searchParams.has("pdf-preview") ? publishedPdf : undefined}),
    ...imageWidthInheritanceWorkflows({open, save, assertSaved, documentBytes, preview, publishedPdf, testPng,
        enabled: url.searchParams.has("image-width-profile")}),
    ...namedStyleWorkflows({open, save, assertSaved, documentBytes, preview,
        enabled: url.searchParams.has("named-style-profile"), fixed: url.searchParams.has("fixed-style-profile"),
        pdfPreview: url.searchParams.has("pdf-preview")}),
    ...commentWorkflows({open, save, assertSaved, documentBytes, preview, publishedPages: url.searchParams.has("pdf-preview") ? publishedPages : undefined}),
];
const canvasHeading = "Compatibility canvas";
const canvasSource = documentBytes(canvasHeading, ":toc:\n", [
    "See link:#details[the details].",
    "",
    "[[details]]",
    "== Details",
    "",
    "Continue reading.",
    "",
].join("\n"));

const inventory = [...fixtures, ...authoring, ...canvasChecks].map(({id}) => id);
if (args.includes("--list")) {
    console.log(inventory.join("\n"));
    process.exit(0);
}
// The ?pdf-preview checks read the published text. The standalone matrix does not.
if (url.searchParams.has("pdf-preview") && !canReadPdfText) {
    skipSuite("run.mjs ?pdf-preview", "Poppler's pdftotext (set PDFTOTEXT or add it to PATH)");
}
const { chromium } = await import(playwrightModule
    ? pathToFileURL(resolve(playwrightModule)).href
    : "playwright");
const browser = await chromium.launch({ channel });

try {
    if (strict && cases.length) {
        const available = new Set(inventory);
        const missing = cases.filter(id => !available.has(id));
        assert(!missing.length, `Unknown or unavailable workflows for this profile: ${missing.join(", ")}`);
    }
    const results = [];
    for (const fixture of fixtures.filter(selected)) results.push(await inFreshEditor((page) => auditEdit(page, fixture)));
    const authored = [];
    for (const fixture of authoring.filter(selected)) authored.push(await inFreshEditor((page) => auditAuthoring(page, fixture)));
    const canvas = [];
    const workflows = canvasChecks.filter(selected);
    async function saveReport() {
        if (!report) return;
        await writeFile(report, JSON.stringify({
            browser: channel, version: browser.version(), profile: url.href,
            imports: results, toolbar: authored, canvas,
            complete: canvas.length === workflows.length,
        }, null, 2) + "\n");
    }
    for (const { id, run } of workflows) {
        if (strict && workflows.length > 20 && canvas.length % 10 === 0) {
            console.error("Canvas workflows completed", canvas.length, "of", workflows.length, "Next", id);
            await saveReport();
        }
        try {
            await inFreshEditor(run);
            canvas.push({ id, outcome: "pass" });
        } catch (error) {
            if (strict) console.error(`${id}: ${error.stack ?? error.message}`);
            canvas.push({ id, outcome: error.message.split("\n")[0] });
        }
    }
    assert(results.length || authored.length || canvas.length, "no matching fixtures");

    console.log(`${channel} ${browser.version()} at ${url.href}`);
    console.log("\nImport, preview, and edit fixtures");
    console.table(results);
    console.log("\nVisual toolbar, undo, and redo fixtures");
    console.table(authored);
    console.log("\nDocument canvas fixtures");
    console.table(canvas);

    await saveReport();
    if (strict && (
        results.some(({ preview, noOp, edit, reopened, error }) => error || preview !== "pass" || noOp !== "pass"
            || edit !== "pass" || reopened !== "pass")
        || authored.some(({ outcome }) => outcome !== "pass")
        || canvas.some(({ outcome }) => outcome !== "pass")
    )) process.exitCode = 1;
} finally {
    await browser.close();
}

async function inFreshEditor(run) {
    const context = await browser.newContext({ acceptDownloads: true, serviceWorkers: "block" });
    let timer;
    try {
        // Keep the fixture run independent of remote assets and previous autosaves.
        await context.route(/^https?:\/\//, (route) => {
            if (new URL(route.request().url()).origin === url.origin) return route.continue();
            return route.abort();
        });
        const page = await context.newPage();
        page.setDefaultTimeout(4000);
        await page.goto(url.href);
        // A page that names no document shows the start screen. Open an empty
        // file there, where the untitled draft used to be. The publishing
        // service's ?pdf-preview page opens its own document.
        const start = page.getByRole("button", { name: "Open file…", exact: true });
        const richText = page.getByRole("button", { name: "Rich text", exact: true });
        await start.or(richText).first().waitFor({timeout: 20000});
        if (await start.isVisible()) await openFromStart(page);
        await keepOneDocument(page);
        await richText.waitFor({timeout: 20000});
        await richText.click();
        assert.equal(await page.locator("textarea.source:visible").count(), 0, "Source should be hidden at the start of the workflow");
        const violations = await watchSource(page);
        // Guard direct browser evaluations and stalled pointer gestures as
        // well as locator actions, which have their own shorter deadline.
        const result = await Promise.race([
            run(page),
            new Promise((_, reject) => {
                timer = setTimeout(() => reject(new Error("Workflow exceeded 180 seconds")), 180000);
            }),
        ]);
        assert.deepEqual(violations, [], "Source was shown or used during the workflow");
        assert.equal(await page.locator("textarea.source:visible").count(), 0, "Source should be hidden at the end of the workflow");
        return result;
    } finally {
        clearTimeout(timer);
        await context.close();
    }
}

// The fixtures work on one document at a time. A document that opens in a
// tab of its own, from Open or New document, closes the tabs before it, and
// their changes are discarded as a writer would confirm.
async function keepOneDocument(page) {
    await page.evaluate(() => {
        const closeOthers = () => {
            const shown = document.querySelector(".asciidoc-editor[data-workspace-scope]:not([hidden])")?.id;
            if (!shown) return;
            const others = [...document.querySelectorAll(".document-tabs [role=tab]")]
                .filter(tab => {
                    const host = document.getElementById(tab.getAttribute("aria-controls"));
                    return host?.matches(".asciidoc-editor[data-workspace-scope]") && host.id !== shown;
                })
                .map(tab => tab.nextElementSibling);
            if (!others.length) return;
            const confirm = window.confirm;
            window.confirm = () => true;
            try {
                // Focus each close button first, as a pointer click does, so
                // focus doesn't stay in a preview frame that is removed.
                for (const close of others) {
                    close.focus();
                    close.click();
                }
            } finally {
                window.confirm = confirm;
            }
        };
        new MutationObserver(closeOthers).observe(document.body, {subtree: true, attributes: true, attributeFilter: ["hidden"]});
    });
}

// Each document opens with the editor's own Open, in a tab of its own, or in
// place when the editor can take it.
async function open(page, id, bytes, heading, extension = "adoc") {
    const filename = `${id}.${extension}`;
    const shown = page.locator(".asciidoc-editor:not([hidden])");
    const before = await shown.getAttribute("id");
    await shown.locator('input[accept=".adoc,.asciidoc,.asc,.txt"]').setInputFiles({
        name: filename,
        mimeType: "text/plain",
        buffer: bytes,
    });
    await page.waitForFunction(({ before, filename }) => {
        const editors = document.querySelectorAll(".asciidoc-editor");
        const editor = document.querySelector(".asciidoc-editor:not([hidden])");
        return editors.length === 1 && (editor?.id !== before
            || editor.querySelector(".preview")?.dataset.documentFilename === filename);
    }, { before, filename });
    await page.locator(`.preview[data-document-filename=${JSON.stringify(filename)}]`).waitFor();
    await preview(page).getByRole("heading", { level: 1, name: heading, exact: true }).waitFor();
}

function preview(page) {
    return page.frameLocator(".asciidoc-editor:not([hidden]) .preview > iframe");
}

async function save(page, expectedFilename) {
    const download = await downloadDraft(page);
    if (expectedFilename) assert.equal(download.suggestedFilename(), expectedFilename);
    const chunks = [];
    for await (const chunk of await download.createReadStream()) chunks.push(chunk);
    return Buffer.concat(chunks);
}

function documentBytes(heading, attributes, body, lineEnding) {
    let document = `= ${heading}\n${attributes ?? ""}\n${body}`;
    if (lineEnding === "crlf") document = document.replaceAll("\n", "\r\n");
    return Buffer.from(document);
}

async function selectText(target, text, selectAll) {
    const input = { text, selectAll };
    const select = (element, { text, selectAll }) => {
        if (!element.isConnected) return null;
        const document = element.ownerDocument;
        const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
            const node = walker.currentNode;
            const index = node.data.indexOf(text);
            const host = node.parentElement.closest("[contenteditable]");
            if (index === -1 || !host?.isContentEditable) continue;

            host.focus();
            if (!host.isConnected) return null;
            if (document.activeElement !== host) return false;
            const range = document.createRange();
            range.setStart(node, selectAll ? index : index + text.length);
            range.setEnd(node, index + text.length);
            const selection = document.getSelection();
            selection.removeAllRanges();
            selection.addRange(range);
            return true;
        }
        return false;
    };
    for (let attempt = 0; attempt < 3; attempt++) {
        const selected = await target.evaluate(select, input);
        if (selected !== null) return selected;
    }
    throw new Error(`The preview kept replacing the text while selecting ${text}`);
}

async function auditMixedLineEndings(page) {
    const heading = "Inspection notes";
    const source = "= Inspection notes\r\n\nCheck the window.\r\n\nRecord the reading.\n\r\nClose the panel.\n";
    const original = Buffer.from(source);
    const edited = Buffer.from(source.replace("Record the reading", "Record the current reading"));
    await open(page, "mixed-line-endings", original, heading);
    assertSaved("save the imported mixed document without an edit", original, await save(page));
    const paragraph = preview(page).getByText("Record the reading.", { exact: true });
    assert(await selectText(paragraph, "the ", false));
    await page.keyboard.insertText("current ");
    await preview(page).getByText("Record the current reading.", { exact: true }).waitFor();
    assertSaved("preserve every original separator while editing a paragraph", edited, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("restore the edited line and its original ending", original, await save(page));
    await open(page, "reopen-mixed-line-endings", edited, heading);
    assertSaved("keep the mixed separators after reopening", edited, await save(page));
    await preview(page).getByText("Record the current reading.", { exact: true }).click();
    await page.getByText("Organize block", { exact: true }).click();
    await page.getByRole("button", { name: "Move block down", exact: true }).click();
    const moved = Buffer.from("= Inspection notes\r\n\nCheck the window.\r\n\nClose the panel.\n\r\nRecord the current reading.\n");
    assertSaved("move a block without changing blank-line separators", moved, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the move and retain every original line ending", edited, await save(page));
}

async function auditDefaultIntroduction(page) {
    const sample = await readFile(new URL("../../assets/sample.adoc", import.meta.url), "utf8");
    const frame = preview(page);
    const paragraph = frame.locator(".paragraph p").filter({hasText: "A Rust + WebAssembly editor"});
    if (!await paragraph.isVisible()) {
        await open(page, "default-introduction", Buffer.from(sample), "AsciiDoc Editor");
    }
    await paragraph.waitFor();
    assert(await selectText(paragraph, "Everything you type", true));
    await page.keyboard.insertText("Your draft");
    const revised = sample.replace("Everything you type", "Your draft");
    assertSaved("edit the formatted sample opening", Buffer.from(revised), await save(page));
    const withBreak = revised.replace("*in the browser* — there is", "*in the browser* +\n— there is");
    await open(page, "default-introduction-with-break", Buffer.from(withBreak), "AsciiDoc Editor");
    await paragraph.locator("br").waitFor({state: "attached"});
    assert(await selectText(paragraph, "no server", true));
    await page.keyboard.insertText("no server process");
    const edited = Buffer.from(withBreak.replace("no server", "no server process"));
    assertSaved("edit below an authored break and retain the opening marks", edited, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("restore the authored break and original text", Buffer.from(withBreak), await save(page));
    await open(page, "default-introduction-reopened", edited, "AsciiDoc Editor");
    assert.equal(await paragraph.locator("code").count(), 2);
    assert.equal(await paragraph.locator("strong").textContent(), "in the browser");
    await paragraph.locator("br").waitFor({state: "attached"});
    assertSaved("reopen the edited sample with all original markup", edited, await save(page));
}

async function auditByteOrderMark(page) {
    const heading = "Gauge instructions";
    const original = "\uFEFF= Gauge instructions\r\n\nRead the pressure gauge.\r\n";
    const edited = original.replace("pressure gauge", "calibrated pressure gauge");
    await open(page, "utf8-with-byte-order-mark", Buffer.from(original), heading);
    assertSaved("preserve the byte-order mark and separators on an untouched save", Buffer.from(original), await save(page));
    assert(await selectText(preview(page).getByText("Read the pressure gauge.", { exact: true }), "the ", false));
    await page.keyboard.insertText("calibrated ");
    assertSaved("preserve the byte-order mark around the visual edit", Buffer.from(edited), await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the edit without changing the byte-order mark", Buffer.from(original), await save(page));
    await open(page, "utf8-byte-order-mark-reopened", Buffer.from(edited), heading);
    assertSaved("keep the byte-order mark after reopening", Buffer.from(edited), await save(page));
    if (url.searchParams.has("pdf-preview")) {
        assert.match((await publishedPages(page)).join("\n"), /Read the calibrated pressure gauge\./);
    }
}

async function dragBetweenText(page, first, firstOffset, last, lastOffset) {
    const iframe = await page.locator(".preview > iframe").boundingBox();
    const textPoint = async (target, offset) => target.evaluate((element, offset) => {
        const range = element.ownerDocument.createRange();
        range.setStart(element.firstChild, offset);
        range.collapse(true);
        const bounds = range.getBoundingClientRect();
        return { x: bounds.x, y: bounds.y + bounds.height / 2 };
    }, offset);
    const from = await textPoint(first, firstOffset);
    const to = await textPoint(last, lastOffset);
    // Playwright's drag-and-drop interception can wait for a native drag in
    // the sandboxed preview. Send the mouse gesture directly to Chromium so
    // this tests selection through the actual editor event handlers.
    const pointer = await page.context().newCDPSession(page);
    const send = (type, x, y, button, buttons) => pointer.send("Input.dispatchMouseEvent", {
        type, x: iframe.x + x, y: iframe.y + y, button, buttons, clickCount: 1,
    });
    try {
        await send("mouseMoved", from.x, from.y, "none", 0);
        await send("mousePressed", from.x, from.y, "left", 1);
        for (let step = 1; step <= 24; step++) {
            const ratio = step / 24;
            await send("mouseMoved", from.x + (to.x - from.x) * ratio, from.y + (to.y - from.y) * ratio, "left", 1);
        }
        await send("mouseReleased", to.x, to.y, "left", 0);
    } finally {
        await pointer.detach();
    }
}

async function auditEdit(page, fixture) {
    const {
        id, attributes, source, selector, text, editedSource, editedAttributes, lineEnding,
        action, linkTarget, editedTarget, editedSelector = selector, proseBeforeLinkEdit,
    } = fixture;
    const heading = `Compatibility ${id}`;
    const input = documentBytes(heading, attributes, source, lineEnding);
    const result = { id, preview: "unmeasured", noOp: "unmeasured", edit: "unmeasured", reopened: "unmeasured" };
    try {
        await open(page, id, input, heading);
        result.noOp = (await save(page)).equals(input) ? "pass" : "bytes differ";
        const target = preview(page).locator(selector).filter({ hasText: text }).first();
        if (!await target.isVisible()) {
            result.preview = "missing target";
            return result;
        }
        result.preview = "pass";
        if (editedSource === undefined) return result;

        if (action === "edit-link") {
            if (proseBeforeLinkEdit) {
                const prose = preview(page).locator(".paragraph p").filter({ hasText: proseBeforeLinkEdit });
                assert(await selectText(prose, proseBeforeLinkEdit, false), "no editable prose run");
                await page.keyboard.insertText(" revised");
            }
            const form = await openLinkEditor(page, text, linkTarget);
            const destination = form.getByLabel("Link to", { exact: true });
            const label = form.getByLabel("Text", { exact: true });
            assert.equal(await destination.inputValue(), linkTarget);
            assert.equal(await label.inputValue(), text);
            if (editedTarget !== undefined) await destination.fill(editedTarget);
            await label.fill(`${text} revised`);
            await form.getByRole("button", { name: "Save link", exact: true }).click();
        } else {
            if (!await selectText(target, text, false)) {
                result.edit = "no editable text run";
                return result;
            }
            await page.keyboard.insertText(" revised");
        }
        // A text field may commit on blur. Let that finish before downloading.
        await page.getByRole("button", { name: "Save .adoc", exact: true }).focus();
        const saved = await save(page);
        const expected = documentBytes(heading, editedAttributes ?? attributes, editedSource, lineEnding);
        if (!saved.equals(expected)) {
            result.edit = saved.equals(input) ? "no change saved" : "unexpected source change";
            if (!saved.equals(input)) showDifference(id, expected, saved);
            return result;
        }
        result.edit = "pass";

        // Switch documents first so the assertion cannot match the still-edited DOM.
        await open(page, "reset", Buffer.from("= Compatibility reset\n"), "Compatibility reset");
        await open(page, `${id}-saved`, saved, heading);
        const reopened = preview(page).locator(editedSelector).filter({ hasText: `${text} revised` }).first();
        result.reopened = await reopened.isVisible() ? "pass" : "missing edited target";
        if (result.reopened === "pass" && editedTarget?.startsWith("#")) {
            await reopened.click();
            assert.equal(await reopened.evaluate((link) => link.ownerDocument.location.hash), editedTarget);
            assert.equal(await preview(page).locator("iframe").count(), 0);
        }
    } catch (error) {
        result.error = error.message.split("\n")[0];
        if (result.preview === "unmeasured") result.preview = "failed to open";
    }
    return result;
}

async function auditAuthoring(page, fixture) {
    const {
        id, title, preview: selector, body, originalBody = paragraph, attributes,
        sectionTarget, linkTarget, absence,
    } = fixture;
    const heading = `Compatibility ${id}`;
    const original = documentBytes(heading, attributes, originalBody);
    const expected = documentBytes(heading, attributes, body);
    let step = "open";
    try {
        await page.clock.install();
        await open(page, id, original, heading);
        step = "apply command";
        if (sectionTarget !== undefined) {
            await chooseCommand(page, "insert", "Add section");
            const form = page.locator("form");
            await form.getByLabel("Link to", { exact: true }).fill(sectionTarget);
            await form.getByLabel("Text", { exact: true }).fill(words);
            await form.getByRole("button", { name: "Add section", exact: true }).click();
        } else {
            const target = preview(page).locator(".paragraph p").filter({ hasText: words }).first();
            assert(await selectText(target, words, true), "no editable text run");
            if (fixture.menu) await chooseCommand(page, fixture.menu, { title });
            else await page.getByTitle(title, { exact: true }).click();
            if (linkTarget) {
                assert.equal(await page.getByLabel("Text", { exact: true }).inputValue(), words);
                await page.getByLabel("Link to", { exact: true }).fill(linkTarget);
                await page.getByRole("button", { name: "Insert link", exact: true }).click();
            }
        }
        assertSaved(id, expected, await save(page));
        await preview(page).locator(selector).filter({ hasText: words }).first().waitFor();
        if (absence) assert.equal(await preview(page).locator(absence).count(), 0);

        // Toolbar commands can render immediately. History records the settled edit.
        await page.clock.runFor(200);
        step = "undo";
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved(`${id}-undo`, original, await save(page));

        step = "redo";
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved(`${id}-redo`, expected, await save(page));
        return { id, outcome: "pass" };
    } catch (error) {
        return { id, outcome: `${step}: ${error.message.split("\n")[0]}` };
    }
}

async function openLinkEditor(page, text, href) {
    await page.getByRole("button", { name: "Edit link", exact: true }).click();
    const form = page.locator("form");
    await form.getByRole("combobox", { name: "Link in document", exact: true })
        .selectOption({ label: `${text} (${href})` });
    return form;
}

async function auditRenameContentsDestination(page) {
    const heading = "Shared contents destination";
    const body = "See <<setup,Configuration>> and link:#setup[the steps].\n\n[[setup]]\n== Setup\n\nInspect the gauge.\n";
    const original = documentBytes(heading, ":toc:\n", body);
    await open(page, "contents-destination", original, heading);
    const canvas = preview(page);
    const entry = canvas.locator("#toc").getByRole("link", { name: "Setup" });
    await entry.hover();
    await canvas.getByRole("button", { name: "Edit link", exact: true }).click();
    const form = page.locator("form.link-panel");
    await form.getByLabel("Link to", { exact: true }).fill("#inspection");
    await form.getByRole("button", { name: "Save link", exact: true }).click();
    await form.waitFor({state:"hidden"});
    assert.equal(await entry.getAttribute("href"), "#inspection");
    for (const label of ["Configuration", "the steps"]) {
        assert.equal(await canvas.getByRole("link", { name: label, exact: true }).getAttribute("href"), "#inspection");
    }
    const changed = await save(page);
    assertSaved("rewrite the heading target and its local links", documentBytes(heading, ":toc:\n", body.replaceAll("setup", "inspection")), changed);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the destination and its local links", original, await save(page));
    await open(page, "contents-destination-reopened", changed, heading);
    assert.equal(await canvas.getByRole("heading", { name: "Setup" }).getAttribute("id"), "inspection");
}

async function auditPublishedContents(page) {
    const heading = "Gauge instructions";
    const body = "Read the introduction.\n\n[[setup]]\n== Set up the gauge\n\nPrepare the gauge.\n\n[[tuning]]\n=== Tune the range\n\nStay within the stated range.\n\n<<<\n\n[[shutdown]]\n== Shut down the gauge\n\nTurn off the gauge.\n";
    const title = "Procedures at a glance";
    await open(page, "publish-configured-contents", documentBytes(heading, "", body, "crlf"), heading);
    const canvas = preview(page);
    const contents = canvas.locator("#toc");
    const settings = page.getByRole("form", { name: "Document settings", exact: true });
    const configure = async () => {
        await chooseCommand(page, "document", "Document settings");
        await settings.waitFor();
    };
    const apply = async () => {
        await settings.getByRole("button", { name: "Apply settings", exact: true }).click();
        await settings.waitFor({state: "hidden"});
    };
    const options = () => settings.getByText("Contents, numbering, and page layout", { exact: true }).click();
    const toggle = () => settings.getByLabel("Show table of contents", { exact: true });
    await configure();
    await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({label: process.env.PDF_TABLE_TEMPLATE});
    await toggle().check();
    await options();
    await settings.getByLabel("Contents title", { exact: true }).fill(title);
    await settings.getByLabel("Contents depth", { exact: true }).fill("1");
    await settings.getByLabel("Contents placement", { exact: true }).selectOption("preamble");
    await settings.getByLabel("Number sections", { exact: true }).check();
    await apply();
    await contents.getByText(title, { exact: true }).waitFor();
    assert.equal(await contents.getByRole("link", { name: /Tune the range/ }).count(), 0);
    await contents.getByRole("link", {name: /Set up the gauge/}).hover();
    await canvas.getByRole("button", {name: "Edit link", exact: true}).click();
    const link = page.locator("form.link-panel");
    await link.getByLabel("Text", {exact: true}).fill("Inspect the gauge");
    await link.getByLabel("Link to", {exact: true}).fill("#inspection");
    await link.getByRole("button", {name: "Save link", exact: true}).click();
    await link.waitFor({state: "hidden"});

    const verify = async () => {
        assert.equal(await contents.getByRole("link", {name: /Inspect the gauge/}).getAttribute("href"), "#inspection");
        const pdf = await publishedPdf(page);
        const links = pdfNamedLinks(pdf);
        assert(links.some(([, name]) => name === "inspection"), "the published contents link the renamed heading");
        assert(links.some(([from, name, to]) => name === "shutdown" && to > from), "the published contents link to the later section");
        assert(!links.some(([, name]) => ["setup", "tuning"].includes(name)), "the old anchor and excluded nested entry do not have contents links");
        const text = extractPdfText(pdf);
        assert.match(text, /Procedures at a glance/);
        assert.match(text, /1\. Inspect the gauge/);
        assert.match(text, /2\. Shut down the gauge/);
    };

    await verify();
    await configure();
    await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({label: process.env.PDF_SECOND_TEMPLATE});
    await apply();
    const themed = await save(page);
    await open(page, "switched-contents-reopened", themed, heading);
    await verify();
    await configure();
    await toggle().uncheck();
    await apply();
    await contents.waitFor({state: "detached"});
    const hidden = await save(page);
    assert(hidden.toString().includes(body.replace("[[setup]]\n== Set up the gauge", "[[inspection]]\n== Inspect the gauge").replaceAll("\n", "\r\n")));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo hiding contents after a template switch", themed, await save(page));
}

async function auditDeleteReferencedSection(page) {
    const heading = "Equipment guide";
    const intro = "See <<setup,*the setup*>> and xref:steps[Details].\n\n";
    const removed = "[[setup]]\n== Setup\n\nRemove this section.\n\n[[steps]]\n=== Details\n\nRemove these details.\n\n";
    const kept = "[[inspection]]\n== Inspection\n\nKeep this section.\n";
    const original = documentBytes(heading, ":toc:\n", intro + removed + kept, "crlf");
    await open(page, "retarget-links-before-removing-a-section", original, heading);
    const canvas = preview(page);
    const old = canvas.getByRole("heading", {name: "Setup", exact: true});
    const panel = page.getByRole("form", {name: "Delete section", exact: true});
    const remove = async () => {
        await old.hover();
        await canvas.getByRole("button", {name: "Delete section", exact: true}).click();
        await panel.waitFor();
    };
    await remove();
    await panel.getByLabel("New link destination", {exact: true}).press("Escape");
    await panel.waitFor({state: "hidden"});
    assertSaved("cancelled deletion retains section and incoming links", original, await save(page));
    await remove();
    await panel.getByLabel("New link destination", {exact: true}).selectOption({label: "Inspection"});
    await panel.getByRole("button", {name: "Delete section and move links", exact: true}).click();
    await panel.waitFor({state: "hidden"});
    await old.waitFor({state: "detached"});
    const expected = documentBytes(heading, ":toc:\n", intro.replace("<<setup,", "<<inspection,").replace("xref:steps[", "xref:inspection[") + kept, "crlf");
    assertSaved("redirect both incoming links and delete the section tree", expected, await save(page));
    assert.equal(await canvas.getByRole("link", {name: "the setup", exact: true}).getAttribute("href"), "#inspection");
    await canvas.getByRole("link", {name: "the setup", exact: true}).locator("strong").waitFor();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the deletion and all link edits together", original, await save(page));
    await open(page, "reopen-redirected-section-links", expected, heading);
    assert.equal(await canvas.getByRole("link", {name: "Details", exact: true}).getAttribute("href"), "#inspection");
    await canvas.getByRole("heading", {name: "Inspection", exact: true}).waitFor();
    if (url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON) {
        const links = pdfNamedLinks(await publishedPdf(page));
        assert(links.filter(([, name]) => name === "inspection").length >= 2);
        assert(!links.some(([, name]) => name === "steps" || name === "setup"));
    }
}

async function auditDeleteReferencedFigure(page) {
    const heading = "Equipment layout";
    const figure = `[[meter]]\n.Gauge position\nimage::data:image/png;base64,${testPng}[Gauge,80,60]\n\n`;
    const intro = "See <<meter,*the figure*>>.\n\n";
    const remaining = "[[inspection]]\n== Inspection\n\nKeep this note.\n";
    const original = documentBytes(heading, "", intro + figure + remaining, "crlf");
    await open(page, "remove-a-referenced-figure", original, heading);
    const canvas = preview(page);
    const link = canvas.getByRole("link", {name: "the figure", exact: true});
    await link.hover();
    await canvas.getByRole("button", {name: "Edit link", exact: true}).click();
    const form = page.locator("form.link-panel");
    await form.getByLabel("Destination in this document", {exact: true}).selectOption({label: "Inspection"});
    await form.getByRole("button", {name: "Save link", exact: true}).click();
    await form.waitFor({state: "hidden"});
    assert.equal(await link.getAttribute("href"), "#inspection");
    await link.locator("strong").waitFor();
    const rewired = await save(page);
    const image = canvas.getByRole("img", {name: "Gauge", exact: true});
    await image.click();
    await page.getByText("Organize block", {exact: true}).click();
    await page.getByRole("button", {name: "Delete image", exact: true}).click();
    await image.waitFor({state: "detached"});
    const removed = documentBytes(heading, "", intro.replace("<<meter,", "<<inspection,") + remaining, "crlf");
    assertSaved("clean figure deletion after moving the link", removed, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo only the figure deletion", rewired, await save(page));
    await open(page, "reopen-after-figure-deletion", removed, heading);
    assert.equal(await image.count(), 0);
    assert.equal(await link.getAttribute("href"), "#inspection");
}

async function auditCanvas(page) {
    // The document opens in an editor of its own, so theme the page, an
    // ancestor of every editor, and fix every canvas's size.
    await page.locator("body").evaluate((body) => {
        body.style.setProperty("--ade-preview-heading-font", "monospace");
        body.style.setProperty("--ade-preview-link", "#245c73");
    });
    await page.addStyleTag({content: ".asciidoc-editor .preview > iframe { width: 720px !important; height: 560px !important }"});
    await open(page, "canvas-fidelity", canvasSource, canvasHeading);

    const content = preview(page).locator("#content");
    const controls = content.locator("button, select, input, [role=button]");
    assert.equal(await controls.count(), 0, "editor controls in rendered document");
    const before = await canvasSnapshot(content);
    assert.deepEqual(before.viewport, [720, 560], "iframe is not at the fixed layout-test size");
    assert.equal(before.toc.text.replace(/\s+/g, " ").trim(), "Table of Contents Details", "unexpected TOC text");
    assert.equal(before.paragraphLink.color, "rgb(36, 92, 115)", "link styling probe was not applied");
    assert.equal(before.heading.font, "monospace", "heading styling probe was not applied");

    const form = await openLinkEditor(page, "the details", "#details");
    assert.equal(await form.getByLabel("Link to", { exact: true }).inputValue(), "#details");
    assert.equal(await form.getByLabel("Text", { exact: true }).inputValue(), "the details");
    assert.deepEqual(await canvasSnapshot(content), before, "opening link form changed the canvas");
    assert.equal(await controls.count(), 0, "link form controls in rendered document");

    await form.getByRole("button", { name: "Close", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assert.deepEqual(await canvasSnapshot(content), before, "closing link form changed the canvas");

    await chooseCommand(page, "insert", "Add section");
    await form.getByLabel("Text", { exact: true }).waitFor();
    assert.deepEqual(await canvasSnapshot(content), before, "opening section form changed the canvas");
    await form.getByRole("button", { name: "Close", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assert.deepEqual(await canvasSnapshot(content), before, "closing section form changed the canvas");
    assertSaved("canvas-fidelity", canvasSource, await save(page));
}

async function canvasSnapshot(content) {
    return content.evaluate((root) => {
        const view = root.ownerDocument.defaultView;
        const measure = (selector) => {
            const element = root.querySelector(selector);
            if (!element) return null;
            const { x, y, width, height } = element.getBoundingClientRect();
            const style = view.getComputedStyle(element);
            return {
                box: [x + view.scrollX, y + view.scrollY, width, height],
                text: element.innerText,
                font: style.fontFamily,
                color: style.color,
                lineHeight: style.lineHeight,
            };
        };
        return {
            viewport: [view.innerWidth, view.innerHeight],
            text: root.innerText,
            toc: measure("#toc"),
            tocLink: measure("#toc a[href='#details']"),
            paragraphLink: measure(".paragraph a[href='#details']"),
            heading: measure("h2#details"),
            list: measure(".ulist ul, .olist ol"),
        };
    });
}

async function auditKeyboardLink(page) {
    await open(page, "keyboard-fragment-link", canvasSource, canvasHeading);
    const link = preview(page).locator(".paragraph a[href='#details']");
    assert(await link.evaluate((anchor) => anchor.parentElement.isContentEditable), "link is outside the editable paragraph");
    const focused = () => link.evaluate((anchor) => anchor.ownerDocument.activeElement === anchor);
    await preview(page).locator("#toc a[href='#details']").focus();
    for (let remainingTabs = 3; remainingTabs > 0 && !await focused(); remainingTabs -= 1) {
        await page.keyboard.press("Tab");
    }
    assert(await focused(), "Tab could not reach the paragraph link");
    await page.keyboard.press("Enter");
    assert.equal(await link.evaluate((anchor) => anchor.ownerDocument.location.hash), "#details", "Enter did not follow the link");
    assert.equal(await preview(page).locator("iframe").count(), 0);
    assertSaved("keyboard-fragment-link", canvasSource, await save(page));

    await link.evaluate((anchor) => { anchor.ownerDocument.location.hash = "content"; });
    await link.focus();
    assert(await focused(), "paragraph link could not be focused directly");
    await page.keyboard.press("Enter");
    assert.equal(await link.evaluate((anchor) => anchor.ownerDocument.location.hash), "#details", "Enter did not follow a directly focused link");
    assert(await link.evaluate((anchor) => anchor.isContentEditable), "link text stayed read-only after navigation");
    assertSaved("keyboard-fragment-link-direct-focus", canvasSource, await save(page));
}

async function auditHoverLink(page) {
    await open(page, "hover-link-pencil", canvasSource, canvasHeading);
    const frame = preview(page);
    const content = frame.locator("#content");
    const before = await canvasSnapshot(content);
    const link = frame.locator(".paragraph a[href='#details']");
    await link.hover();

    const pencil = frame.getByRole("button", { name: "Edit link", exact: true });
    await pencil.hover();
    assert.deepEqual(await canvasSnapshot(content), before, "the rollover changed the document geometry");
    assert.equal(await content.locator("button").count(), 0, "the pencil entered the document");
    await pencil.click();

    const form = page.locator("form.link-panel");
    assert.equal(await form.getByLabel("Link to", { exact: true }).inputValue(), "#details");
    assert.equal(await form.getByLabel("Text", { exact: true }).inputValue(), "the details");
    assert.equal(await form.getByRole("combobox", { name: "Link in document" }).count(), 0);
    await form.getByRole("button", { name: "Close", exact: true }).click();

    await link.focus();
    await page.keyboard.press("Alt+Enter");
    assert.equal(await form.getByLabel("Link to", { exact: true }).inputValue(), "#details");
    await form.getByRole("button", { name: "Close", exact: true }).click();
    assertSaved("hover-link-pencil", canvasSource, await save(page));
}

async function auditChooseLinkHeading(page) {
    const heading = "Gauge instructions";
    const body = "Read the instructions.\n\n<<<\n\n[[inspection]]\n== Inspect the assembly\n\nLook for damage.\n\n<<<\n\n[[alignment]]\n== Align the gauge\n\nAlign the gauge with the bracket.\n";
    const original = documentBytes(heading, "", body, "crlf");
    await open(page, "choose-link-heading", original, heading);
    const canvas = preview(page);
    assert(await selectText(canvas.getByText("Read the instructions.", {exact: true}), "instructions", true));
    await page.getByTitle("Insert a link", {exact: true}).click();
    const form = page.locator("form.link-panel");
    const destination = form.getByLabel("Destination in this document", {exact: true});
    await destination.selectOption({label: "Inspect the assembly"});
    assert.equal(await form.getByLabel("Link to", {exact: true}).inputValue(), "#inspection");
    await form.getByRole("button", {name: "Insert link", exact: true}).click();
    const link = canvas.getByRole("link", {name: "instructions", exact: true});
    await link.waitFor();
    const linked = documentBytes(heading, "", body.replace("instructions.", "xref:inspection[instructions]."), "crlf");
    assertSaved("the heading picker authors a native cross-reference", linked, await save(page));
    await link.hover();
    await canvas.getByRole("button", {name: "Edit link", exact: true}).click();
    assert.equal(await destination.inputValue(), "#inspection");
    await destination.selectOption({label: "Align the gauge"});
    await form.getByRole("button", {name: "Save link", exact: true}).click();
    const moved = Buffer.from(linked.toString().replace("xref:inspection", "xref:alignment"));
    assertSaved("edit the cross-reference through the link pencil", moved, await save(page));
    await open(page, "heading-reference-reopened", moved, heading);
    assert.equal(await link.getAttribute("href"), "#alignment");
    if (url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON) {
        assert.deepEqual(pdfNamedLinks(await publishedPdf(page)), [[0, "alignment", 2]]);
    }
}

async function auditNewDocument(page) {
    const title = "New workshop guide";
    const body = "Read the instructions before starting.";
    const frame = preview(page);
    // Start from a document with content, so the check below proves that the
    // new document doesn't carry the earlier document's text.
    const sample = await readFile(new URL("../../assets/sample.adoc", import.meta.url));
    await open(page, "new-document-base", sample, "AsciiDoc Editor");
    assert.ok(await frame.locator("#content").getByText("Getting started").count() > 0,
        "the earlier document shows its own text");
    assert.equal(await page.locator("textarea.source").isVisible(), false);

    await page.getByRole("button", { name: "New document", exact: true }).click();
    const settings = page.getByRole("form", { name: "Document settings" });
    assert.equal(await settings.getByRole("textbox", { name: "Title", exact: true }).inputValue(), "");
    await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: "Book" });
    await settings.getByRole("textbox", { name: "Title", exact: true }).fill(title);
    await settings.getByRole("textbox", { name: "Author", exact: true }).fill("Alex Writer");
    await settings.getByRole("button", { name: "Create document", exact: true }).click();
    await frame.getByRole("heading", { level: 1, name: title, exact: true }).waitFor();
    assert.equal(await frame.locator("#content").getByText("Getting started").count(), 0);

    await page.keyboard.insertText(body);
    await frame.getByText(body, { exact: true }).waitFor();
    await chooseCommand(page, "insert", { title: "Insert a page break after the current block" });
    const saved = await save(page, "New workshop guide.adoc");
    assert.match(saved.toString(), /^= New workshop guide\n:author: Alex Writer\n:doctype: book\n\n/);
    assert.match(saved.toString(), /Read the instructions before starting\.\n\n<<<(?:\n|$)/);

    await open(page, "reset-before-reopening-new", Buffer.from("= Reset\n"), "Reset");
    await open(page, "new-workshop-guide", saved, title, "asc");
    assertSaved("reopen-asc-file", saved, await save(page, "new-workshop-guide.asc"));
    await frame.getByText(body, { exact: true }).waitFor();
    await chooseCommand(page, "document", "Document settings");
    const picker = settings.getByRole("combobox", { name: "Template", exact: true });
    assert.equal(await picker.locator("option:checked").textContent(), "Book");
    assert.equal(await settings.getByRole("textbox", { name: "Author", exact: true }).inputValue(), "Alex Writer");
}

async function auditRemoveLink(page) {
    const heading = "Remove a link";
    const original = documentBytes(heading, "", "Read link:handbook.html[*the handbook*] and link:checklist.html[the checklist].\n");
    const frame = preview(page);
    await open(page, "remove-link", original, heading);
    await frame.getByRole("link", { name: "the handbook", exact: true }).hover();
    await frame.getByRole("button", { name: "Edit link", exact: true }).click();
    await page.getByRole("button", { name: "Remove link", exact: true }).click();
    await frame.locator(".paragraph strong").getByText("the handbook", { exact: true }).waitFor();
    assert.equal(await frame.getByRole("link", { name: "the handbook", exact: true }).count(), 0);
    await frame.getByRole("link", { name: "the checklist", exact: true }).waitFor();
    const unlinked = await save(page);
    assertSaved("unlink-label", Buffer.from(original.toString().replace("link:handbook.html[*the handbook*]", "*the handbook*")), unlinked);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-unlink-label", original, await save(page));
}

async function auditNestedListSibling(page) {
    const heading = "Nested list";
    const source = documentBytes(heading, undefined, "* First item\n** Existing child\n* Last item\n");
    const expected = documentBytes(heading, undefined, "* First item\n** Existing child\n* New item\n* Last item\n");
    const first = preview(page).locator(".ulist li > p").getByText("First item", { exact: true });
    await open(page, "nested-list", source, heading);
    await first.click();
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await page.keyboard.insertText("New item");
    assertSaved("nested-list-enter", expected, await save(page));

    await open(page, "reset-nested-list", source, heading);
    await first.click();
    await page.getByRole("button", { name: "Insert item after", exact: true }).click();
    await page.keyboard.insertText("New item");
    assertSaved("nested-list-context-action", expected, await save(page));
}

async function auditEditAuthoredBullets(page) {
    const heading = "Bullet text";
    const frame = preview(page);
    await page.getByRole("button", { name: "New document", exact: true }).click();
    const settings = page.getByRole("form", { name: "Document settings", exact: true });
    await settings.getByRole("textbox", { name: "Title", exact: true }).fill(heading);
    await settings.getByRole("button", { name: "Create document", exact: true }).click();
    await frame.getByRole("heading", { name: heading, exact: true }).waitFor();
    assert.equal(await page.locator("textarea.source").isVisible(), false);
    await page.keyboard.insertText("Things we'll do");
    await page.getByTitle("Bulleted list", { exact: true }).click();
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await page.keyboard.insertText("Things we won't do");
    const authored = await save(page);
    assert.match(authored.toString(), /\* Things we'll do\n\* Things we won't do/);
    await open(page, "authored-bullets", authored, heading);
    const items = frame.locator(".ulist li > p");
    assert.equal(await items.count(), 2);
    assert(await selectText(items.nth(0), "do", true), "The first bullet is read-only");
    await page.keyboard.insertText("try");
    assert(await selectText(items.nth(1), "do", true), "The second bullet is read-only");
    await page.keyboard.insertText("buy");
    const edited = await save(page);
    const expected = Buffer.from(authored.toString().replace("we'll do", "we'll try").replace("won't do", "won't buy"));
    assertSaved("edit-authored-bullets", expected, edited);
    await open(page, "authored-bullets-reopened", edited, heading);
    await items.nth(0).getByText("Things we’ll try", { exact: true }).waitFor();
    await items.nth(1).getByText("Things we won’t buy", { exact: true }).waitFor();
}

async function auditSplitProjectedListItem(page) {
    const heading = "Projected item splitting";
    const body = "* Things we'll do next\n** Existing child\n* Things we won't do\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    await open(page, "split-projected-list", original, heading);
    const first = preview(page).locator(".ulist li > p").first();
    assert(await selectText(first, "do", false));
    await page.keyboard.press("Enter");
    const expected = documentBytes(heading, "", body.replace("do next\n** Existing child", "do\n** Existing child\n* next"), "crlf");
    const split = await save(page);
    assertSaved("split-projected-list-item", expected, split);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-projected-list-split", original, await save(page));
    await open(page, "split-list-reopened", split, heading);
    await preview(page).getByText("next", { exact: true }).waitFor();
    assert.equal(await first.locator("xpath=.././/li/p").textContent(), "Existing child");
}

async function auditDeleteSection(page) {
    const heading = "Delete a section";
    const original = documentBytes(heading, ":toc:\n", [
        "== First", "", "Leave the first section.", "",
        "== Remove this section", "", "Remove this paragraph.", "",
        "=== Child", "", "Remove this child.", "",
        "== Last", "", "Leave the last section.", "",
    ].join("\n"));
    const expected = documentBytes(heading, ":toc:\n", [
        "== First", "", "Leave the first section.", "",
        "== Last", "", "Leave the last section.", "",
    ].join("\n"));
    await open(page, "delete-section", original, heading);
    const frame = preview(page);
    const removed = frame.getByRole("heading", { level: 2, name: "Remove this section" });
    await removed.hover();
    const trash = frame.getByRole("button", { name: "Delete section", exact: true });
    assert.equal(await frame.locator("#content button").count(), 0);
    let prompt;
    page.once("dialog", (dialog) => { prompt = dialog.message(); return dialog.accept(); });
    await trash.click();
    assert.match(prompt, /Remove this section.*all its contents/);
    assert.equal(await frame.locator("#toc").getByText("Remove this section").count(), 0);
    const next = frame.getByRole("heading", { level: 2, name: "Last" });
    assert(await next.evaluate((node) => node === node.ownerDocument.activeElement));
    assertSaved("delete-section-body", expected, await save(page));

    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert(await removed.evaluate((node) => node === node.ownerDocument.activeElement));
    assertSaved("delete-section-undo", original, await save(page));
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    assertSaved("delete-section-redo", expected, await save(page));
}

function assertSaved(id, expected, saved) {
    if (saved.equals(expected)) return;
    showDifference(id, expected, saved);
    throw new Error("saved bytes differ");
}

async function auditImageInsertion(page) {
    const heading = "Image insertion";
    const body = "* Gather the tools\n** Check the sizes\n* Assemble the fittings\n\nKeep this note.\n";
    await page.setViewportSize({ width: 900, height: 760 });
    await open(page, "image-insertion", documentBytes(heading, "", body), heading);
    const frame = preview(page);
    const list = frame.locator(".ulist > ul").first();
    await list.getByText("Assemble the fittings", { exact: true }).click();
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await page.keyboard.insertText("Check the assembly");
    await list.getByText("Check the assembly", { exact: true }).waitFor();

    await page.getByTitle("Insert an image", { exact: true }).click();
    const panel = page.getByRole("form", { name: "Insert image", exact: true });
    await panel.getByText("After the bulleted list", { exact: true }).waitFor();
    const pageTitle = await frame.getByRole("heading", { name: heading, exact: true }).boundingBox();
    const imagePanel = await panel.boundingBox();
    assert(pageTitle.x + pageTitle.width <= imagePanel.x || imagePanel.x + imagePanel.width <= pageTitle.x ||
        pageTitle.y + pageTitle.height <= imagePanel.y || imagePanel.y + imagePanel.height <= pageTitle.y,
        "the image panel obscures the page title");

    await panel.locator('input[type="file"]').setInputFiles({
        name: "broken.png", mimeType: "image/png", buffer: Buffer.from("invalid image"),
    });
    await panel.getByRole("alert").getByText(/could not be opened as an image/).waitFor();
    assert.equal(await frame.locator("#content img").count(), 0, "an invalid file changed the document");

    const [chooser] = await Promise.all([
        page.waitForEvent("filechooser"),
        panel.getByRole("button", { name: "Choose image…", exact: true }).click(),
    ]);
    await chooser.setFiles({ name: "assembly.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64") });
    await panel.getByText("assembly.png", { exact: true }).waitFor();
    assert.equal(await frame.locator("#content img").count(), 0, "choosing a file committed the edit");
    await panel.getByRole("textbox", { name: "Description", exact: true }).fill("Two bolts, one nut");
    await panel.getByRole("button", { name: "Insert image", exact: true }).click();

    const image = frame.getByRole("img", { name: "Two bolts, one nut", exact: true });
    await image.waitFor();
    assert.equal(await image.evaluate((img) => img.naturalWidth), 8);
    assert.equal(await frame.locator(".ulist").count(), 2, "the insertion split the list");
    assert.equal(await frame.locator(".ulist:has(+ .imageblock)").count(), 1);
    assert.equal(await frame.locator(".imageblock + .paragraph").innerText(), "Keep this note.");
    const saved = await save(page);
    assert.match(saved.toString(), /\* Check the assembly\n\nimage::data:image\/png;base64,/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    await image.waitFor({ state: "detached" });
    await list.getByText("Check the assembly", { exact: true }).waitFor();
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    await image.waitFor();
    await open(page, "reopen-image", saved, heading);
    await image.waitFor();
    assert.equal(await image.evaluate((img) => img.naturalWidth), 8);
    assertSaved("reopen-image", saved, await save(page));
}

async function auditImageProperties(page) {
    const heading = "Image properties";
    const data = `data:image/png;base64,${testPng}`;
    const original = documentBytes(heading, "", `.Assembly\nimage::${data}[Before,8,6,role=detail]\n\nKeep this note.\n`);
    await open(page, "image-properties", original, heading);
    const frame = preview(page);
    await frame.getByRole("img", { name: "Before", exact: true }).hover();
    await frame.getByRole("button", { name: "Edit image", exact: true }).click();
    const panel = page.getByRole("form", { name: "Edit image", exact: true });
    await panel.getByText("Embedded image", { exact: true }).waitFor();
    const description = panel.getByRole("textbox", { name: "Description", exact: true });
    assert.equal(await description.inputValue(), "Before");
    await description.fill("Two bolts, one nut");
    await panel.getByRole("button", { name: "Apply image changes", exact: true }).click();
    await frame.getByRole("img", { name: "Two bolts, one nut", exact: true }).waitFor();
    const expected = Buffer.from(original.toString().replace("[Before,8,6,role=detail]", '["Two bolts, one nut",8,6,role=detail]'));
    assertSaved("edit-image-properties", expected, await save(page));
}

async function auditCancelImageProperties(page) {
    const heading = "Cancel image properties";
    const original = documentBytes(heading, "", `image::data:image/png;base64,${testPng}[Figure,8,6]\n\nRead this note.\n`);
    await open(page, "cancel-image-properties", original, heading);
    const frame = preview(page);
    const image = frame.getByRole("img", { name: "Figure", exact: true });
    const panel = page.getByRole("form", { name: "Edit image", exact: true });
    await image.hover();
    await frame.getByRole("button", { name: "Edit image", exact: true }).click();
    await panel.getByLabel("Description", { exact: true }).fill("Discarded description");
    await frame.getByText("Read this note.", { exact: true }).click();
    await page.keyboard.press("Escape");
    await panel.waitFor({ state: "hidden" });
    assert(await image.evaluate((img) => img.closest(".imageblock") === img.ownerDocument.activeElement),
        "Escape did not return focus to the selected image");
    assertSaved("cancel-image-properties", original, await save(page));
    await image.hover();
    await frame.getByRole("button", { name: "Edit image", exact: true }).click();
    await panel.getByRole("button", { name: "Choose image…", exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await panel.waitFor({ state: "hidden" });
    assertSaved("cancel-image-properties-immediately", original, await save(page));
}

async function auditImageAfterHeader(page) {
    const heading = "Image after metadata";
    const attributes = ":author: Alex Writer\n:doctype: book\n";
    const data = `data:image/png;base64,${testPng}`;
    await open(page, "image-after-header", documentBytes(heading, attributes, "Keep this paragraph.\n"), heading);
    await preview(page).getByRole("heading", { name: heading, exact: true }).click();
    await page.getByTitle("Insert an image", { exact: true }).click();
    const panel = page.getByRole("form", { name: "Insert image", exact: true });
    await panel.getByText("After the document header", { exact: true }).waitFor();
    await panel.getByRole("textbox", { name: "Image URL or path", exact: true }).fill(data);
    await panel.getByRole("textbox", { name: "Description", exact: true }).fill("Diagram");
    await panel.getByRole("button", { name: "Insert image", exact: true }).click();
    const expected = documentBytes(heading, attributes, `image::${data}[Diagram]\n\nKeep this paragraph.\n`);
    assertSaved("insert-image-after-header", expected, await save(page));
}

async function auditMediaProperties(page) {
    const heading = "Media properties";
    const frame = preview(page);
    const original = documentBytes(heading, "", ".Inspect the panel\nvideo::inspection.mp4[width=320,height=180,poster=cover.png]\n\nListen to the result.\n\naudio::result.ogg[]\n");
    await open(page, "media-properties", original, heading);
    const video = frame.locator(".videoblock");
    await video.press("Alt+Enter");
    const form = page.getByRole("form", { name: "Video properties", exact: true });
    await form.getByLabel("Video URL or path", { exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await form.waitFor({state: "hidden"});
    assertSaved("cancel the newly opened video properties without clicking a field", original, await save(page));
    await video.press("Alt+Enter");
    assert.equal(await form.getByLabel("Video URL or path", { exact: true }).inputValue(), "inspection.mp4");
    await form.getByLabel("Poster image URL or path", { exact: true }).fill("inspection.png");
    await form.getByText("Playback", { exact: true }).click();
    await form.getByLabel("Start (seconds)", { exact: true }).fill("3");
    await form.getByLabel("Loop", { exact: true }).check();
    await form.getByText("Size and alignment", { exact: true }).click();
    await form.getByLabel("Width (px)", { exact: true }).fill("480");
    await form.getByLabel("Alignment", { exact: true }).selectOption("center");
    await form.getByRole("button", { name: "Apply media properties", exact: true }).click();
    await video.locator('video[width="480"][loop]').waitFor();
    const audio = frame.locator(".audioblock");
    await audio.press("Alt+Enter");
    const audioForm = page.getByRole("form", { name: "Audio properties", exact: true });
    await audioForm.getByLabel("Audio URL or path", {exact: true}).waitFor();
    await page.keyboard.press("Escape");
    await audioForm.waitFor({state: "hidden"});
    await audio.press("Alt+Enter");
    await audioForm.getByLabel("Caption", { exact: true }).fill("Recorded result");
    await audioForm.getByRole("button", { name: "Apply media properties", exact: true }).click();
    await audio.getByText("Recorded result", { exact: true }).waitFor();
    const edited = await save(page);
    assert.match(edited.toString(), /width="?480/);
    assert.match(edited.toString(), /start="?3/);
    assert.match(edited.toString(), /poster="?inspection\.png/);
    assert.match(edited.toString(), /\.Recorded result\naudio::result\.ogg/);
    await open(page, "media-properties-reopened", edited, heading);
    await video.locator('video[width="480"][loop]').waitFor();
    await audio.getByText("Recorded result", { exact: true }).waitFor();
}

async function auditMediaPosterFile(page) {
    const heading = "Equipment walk-through";
    const target = "https://example.test/inspection.mp4";
    const body = `.Inspect the control panel\nvideo::${target}[width=320,height=180,opts=muted]\n\nRetain this note.\n`;
    const bytes = text => documentBytes(heading, "", text, "crlf");
    const original = bytes(body);
    const data = `data:image/png;base64,${testPng}`;
    const updated = bytes(body.replace("opts=muted]", `opts=muted,poster="${data}"]`));
    const surface = preview(page);
    const block = surface.locator(".videoblock");
    const form = page.getByRole("form", {name: "Video properties", exact: true});
    const edit = async () => {
        await block.press("Alt+Enter");
        await form.waitFor();
    };
    const choose = async () => {
        const [file] = await Promise.all([page.waitForEvent("filechooser"),
            form.getByRole("button", {name: "Choose poster image…", exact: true}).click()]);
        await file.setFiles({name: "control-panel.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64")});
        await form.getByText("control-panel.png", {exact: true}).waitFor();
    };
    const apply = async () => {
        await form.getByRole("button", {name: "Apply media properties", exact: true}).click();
        await form.waitFor({state: "hidden"});
    };
    await open(page, "choose-video-poster", original, heading);
    await edit();
    await choose();
    await page.keyboard.press("Escape");
    await form.waitFor({state: "hidden"});
    assertSaved("cancel the newly chosen poster", original, await save(page));
    await edit();
    await choose();
    assert.equal(await form.getByLabel("Poster image URL or path", {exact: true}).inputValue(), "");
    await apply();
    assert.equal(await block.locator("video").getAttribute("poster"), data);
    assertSaved("embed the poster while retaining the video and its playback options", updated, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the entire poster replacement", original, await save(page));
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await open(page, "reopen-video-poster", updated, heading);
    await edit();
    await form.getByText("Embedded poster image", {exact: true}).waitFor();
    await apply();
    assertSaved("reapplying an embedded poster leaves the file exact", updated, await save(page));
    if (url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON) {
        const pdf = await publishedPdf(page);
        assert(pdfLinkReport(pdf).urls.includes(target));
        const code = "import sys, io, pdfplumber\nwith pdfplumber.open(io.BytesIO(sys.stdin.buffer.read())) as pdf:\n    assert sum(len(page.images) for page in pdf.pages) == 1\n";
        execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", code], {input: pdf});
    }
    await edit();
    await form.getByRole("button", {name: "Remove poster image", exact: true}).click();
    await apply();
    assertSaved("remove the poster and preserve the caption and video", original, await save(page));
}

async function auditPublishedMedia(page) {
    const heading = "Equipment recordings";
    const intro = "Read the procedure before starting the equipment.";
    const videoUrl = "https://example.test/inspection.mp4";
    const audioUrl = "https://example.test/recording.ogg";
    await open(page, "author-media-for-publishing", documentBytes(heading, "", `${intro}\n`, "crlf"), heading);
    const canvas = preview(page);
    const add = async (label, caption, target) => {
        await canvas.getByText(intro, {exact: true}).click();
        await chooseCommand(page, "insert", "Insert block…");
        const form = page.getByRole("form", {name: "Insert block", exact: true});
        await form.getByLabel("Block type", {exact: true}).selectOption({label});
        await form.getByLabel("Title", {exact: true}).fill(caption);
        await form.getByLabel("Media URL or path", {exact: true}).fill(target);
        await form.getByRole("button", {name: "Insert", exact: true}).click();
    };
    await add("Video", "Equipment inspection clip", videoUrl);
    await add("Audio", "Recorded service note", audioUrl);
    const authored = await save(page);
    assert.match(authored.toString(), /\.Equipment inspection clip\r\nvideo::https:\/\/example\.test\/inspection\.mp4\[/);
    assert.match(authored.toString(), /\.Recorded service note\r\naudio::https:\/\/example\.test\/recording\.ogg\[/);
    await open(page, "published-media-reopened", authored, heading);
    await canvas.locator("video[controls]").waitFor();
    await canvas.locator("audio[controls]").waitFor();
    const video = canvas.locator(".videoblock");
    await video.press("Alt+Enter");
    const form = page.getByRole("form", {name: "Video properties", exact: true});
    await form.getByLabel("Caption", {exact: true}).fill("Equipment inspection walkthrough");
    await form.getByRole("button", {name: "Apply media properties", exact: true}).click();
    assertSaved("edit reopened media and preserve its delivery URL", Buffer.from(authored.toString().replace("Equipment inspection clip", "Equipment inspection walkthrough")), await save(page));
    const pdf = await publishedPdf(page);
    const urls = pdfLinkReport(pdf).urls;
    assert(urls.includes(videoUrl) && urls.includes(audioUrl), "The PDF should link to the original audio and video");
    const text = extractPdfText(pdf);
    assert.match(text, /Equipment inspection walkthrough/);
    assert.match(text, /Recorded service note/);

    const poster = `data:image/png;base64,${testPng}`;
    await video.press("Alt+Enter");
    await form.getByLabel("Poster image URL or path", { exact: true }).fill(poster);
    await form.getByText("Size and alignment", { exact: true }).click();
    await form.getByLabel("Width (px)", { exact: true }).fill("96");
    await form.getByRole("button", { name: "Apply media properties", exact: true }).click();
    await video.locator('video[width="96"]').waitFor();
    assert.equal(await video.locator("video").getAttribute("poster"), poster);
    const withPoster = await save(page);
    await open(page, "published-video-poster", withPoster, heading);
    assert.equal(await video.locator("video").getAttribute("poster"), poster);
    assertSaved("the video poster survives reopen", withPoster, await save(page));
    const posterPdf = await publishedPdf(page);
    assert(pdfLinkReport(posterPdf).urls.includes(videoUrl), "The PDF poster should link to the original video");
    const width = Number(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["tests/pdf_image_width.py"], { input: posterPdf, encoding: "utf8" }));
    assert(Math.abs(width - 72) < 0.1, `Expected a 72 pt poster, measured ${width} pt`);
}

async function auditSvgDisplay(page) {
    const heading = "Graphic display";
    const frame = preview(page);
    const original = documentBytes(heading, "", ".Flow\nimage::graphic.svg[Flow diagram,64,48,role=graphic]\n\nKeep this paragraph.\n");
    await open(page, "svg-display", original, heading);
    await frame.locator(".imageblock").press("Alt+Enter");
    const form = page.getByRole("form", { name: "Edit image", exact: true });
    await form.getByText("SVG display", { exact: true }).click();
    await form.getByLabel("SVG display mode", { exact: true }).selectOption("interactive");
    await form.getByLabel("Fallback image URL or path", { exact: true }).fill("graphic.png");
    await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
    const edited = await save(page);
    assert.match(edited.toString(), /role=graphic/);
    assert.match(edited.toString(), /interactive/);
    assert.match(edited.toString(), /fallback="?graphic\.png/);
    await open(page, "svg-display-reopened", edited, heading);
    await frame.locator(".imageblock").press("Alt+Enter");
    await form.getByText("SVG display", { exact: true }).click();
    assert.equal(await form.getByLabel("SVG display mode", { exact: true }).inputValue(), "interactive");
    assert.equal(await form.getByLabel("Fallback image URL or path", { exact: true }).inputValue(), "graphic.png");
}

async function auditLargeImage(page) {
    page.setDefaultTimeout(20000);
    const heading = "Large photo";
    await open(page, "large-photo", documentBytes(heading, "", "The photo follows.\n"), heading);
    await preview(page).getByText("The photo follows.", { exact: true }).click();
    await page.getByTitle("Insert an image", { exact: true }).click();
    const panel = page.getByRole("form", { name: "Insert image", exact: true });

    const photo = await panel.locator('input[type="file"]').evaluate(async (input) => {
        const canvas = document.createElement("canvas");
        canvas.width = 2800;
        canvas.height = 2000;
        const context = canvas.getContext("2d");
        const pixels = context.createImageData(canvas.width, canvas.height);
        let seed = 41;
        for (let i = 0; i < pixels.data.length; i += 4) {
            seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
            pixels.data[i] = seed >>> 24;
            pixels.data[i + 1] = seed >>> 16;
            pixels.data[i + 2] = seed >>> 8;
            pixels.data[i + 3] = 255;
        }
        context.putImageData(pixels, 0, 0);
        const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.98));
        const transfer = new DataTransfer();
        transfer.items.add(new File([blob], "sample.photo.JPG", { type: blob.type }));
        input.files = transfer.files;
        input.dispatchEvent(new Event("change", { bubbles: true }));
        const hash = [...new Uint8Array(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer()))];
        return { bytes: blob.size, hash };
    });
    assert(photo.bytes > 5 * 1024 * 1024, `fixture must exceed browser localStorage capacity, got ${photo.bytes}`);
    await panel.getByText("sample.photo.JPG", { exact: true }).waitFor({ timeout: 15000 });
    await panel.getByRole("button", { name: "Insert image", exact: true }).click();
    const image = preview(page).getByRole("img", { name: "sample.photo", exact: true });
    await image.waitFor({ timeout: 20000 });
    await image.evaluate((img) => img.decode());
    assert.equal(await image.evaluate((img) => img.naturalWidth), 2800);

    const pdfButton = page.getByRole("button", { name: "PDF preview", exact: true });
    if (await pdfButton.count()) {
        const [pdf] = await Promise.all([
            page.waitForResponse((response) =>
                new URL(response.url()).pathname === "/api/pdf-preview"
                && response.request().method() === "POST", { timeout: 90000 }),
            pdfButton.click(),
        ]);
        assert(pdf.ok(), `the PDF preview rejected the JPEG (HTTP ${pdf.status()})`);
        assert.equal((await pdf.body()).subarray(0, 5).toString(), "%PDF-");
        await page.getByRole("link", { name: "Open PDF", exact: true }).waitFor();
        await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    }

    const saved = await save(page);
    const encoded = saved.toString().match(/image::data:image\/jpeg;base64,([A-Za-z0-9+/=]+)\[/)?.[1];
    assert(encoded, "the JPEG is missing from the saved AsciiDoc");
    const { createHash } = await import("node:crypto");
    const digest = createHash("sha256").update(Buffer.from(encoded, "base64")).digest();
    assert(digest.equals(Buffer.from(photo.hash)), "the saved JPEG bytes changed");
    const reset = "Empty page";
    await open(page, "clear-large-photo", documentBytes(reset, "", ""), reset);
    await image.waitFor({ state: "detached" });
    await open(page, "large-photo-reopened", saved, heading);
    await image.waitFor({ timeout: 20000 });
    await image.evaluate((img) => img.decode());
    assert.equal(await image.evaluate((img) => img.naturalWidth), 2800);
    console.log(`Verified ${(photo.bytes / 1024 / 1024).toFixed(1)} MiB JPEG through import and exact AsciiDoc save and reopen.`);
}

async function auditImageLayout(page) {
    const heading = "Figure layout";
    const data = `data:image/png;base64,${testPng}`;
    const body = `[[diagram]]\nimage::${data}[Diagram,8,6,role=detail]\n\nRetain this note.\n`;
    await open(page, "image-layout", documentBytes(heading, "", body), heading);
    const frame = preview(page);
    await frame.getByRole("img", { name: "Diagram", exact: true }).hover();
    await frame.getByRole("button", { name: "Edit image", exact: true }).click();
    const panel = page.getByRole("form", { name: "Edit image", exact: true });
    await panel.getByText("Size, alignment, and caption", { exact: true }).click();
    assert.equal(await panel.getByLabel("Width (px)", { exact: true }).inputValue(), "8");
    await panel.getByLabel("Width (px)", { exact: true }).fill("80");
    await panel.getByLabel("Height (px)", { exact: true }).fill("60");
    await panel.getByLabel("PDF width", { exact: true }).fill("40mm");
    await panel.getByLabel("Alignment", { exact: true }).selectOption("center");
    await panel.getByLabel("Caption", { exact: true }).fill("Assembly overview");
    await panel.getByRole("button", { name: "Apply image changes", exact: true }).click();
    const image = frame.locator(".imageblock.text-center img");
    await image.waitFor();
    assert.equal(await image.getAttribute("width"), "80");
    assert.equal(await image.getAttribute("height"), "60");
    await frame.locator(".imageblock .title").getByText(/Assembly overview/).waitFor();
    const saved = await save(page);
    assert.match(saved.toString(), /\.Assembly overview\n/);
    assert.match(saved.toString(), /\[Diagram,80,60,role=detail,[^\n]*pdfwidth=40mm[^\n]*\]/);
    assert.match(saved.toString(), /align=center/);
    assert.match(saved.toString(), /\[\[diagram\]\]/);
}

async function auditFigureResize(page) {
    const heading = "Resize a figure";
    const data = `data:image/png;base64,${testPng}`;
    const body = `.Assembly overview\n[[assembly]]\nimage::${data}[Diagram,80,60,role=detail,pdfwidth=40mm]\n\nRetain this note.\n`;
    const original = documentBytes(heading, "", body, "crlf");
    await open(page, "resize-figure", original, heading);
    const frame = preview(page);
    const image = frame.getByRole("img", { name: "Diagram", exact: true });
    const grip = frame.getByRole("button", { name: "Resize image", exact: true });
    const drag = async (delta) => {
        await image.hover();
        await grip.waitFor();
        const bounds = await grip.boundingBox();
        const x = bounds.x + bounds.width / 2;
        const y = bounds.y + bounds.height / 2;
        await page.mouse.move(x, y);
        await page.mouse.down();
        await page.mouse.move(x + delta, y + delta * 0.75, {steps: 8});
    };
    const start = await image.boundingBox();
    await drag(36);
    await page.keyboard.press("Escape");
    await page.mouse.up();
    assertSaved("cancelled resize", original, await save(page));

    await drag(40);
    await page.mouse.up();
    await frame.locator("img[width='120'][height='90']").waitFor();
    const end = await image.boundingBox();
    assert.equal(end.width - start.width, 40);
    assert.equal(end.height - start.height, 30);
    const expected = documentBytes(heading, "", body.replace("Diagram,80,60", "Diagram,120,90"), "crlf");
    assertSaved("resize only changes screen dimensions", expected, await save(page));
    assert.equal(await frame.locator("#content").getByRole("button", { name: "Resize image", exact: true }).count(), 0);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("resize undo", original, await save(page));
    await open(page, "reopen-resized-figure", expected, heading);
    await frame.locator("img[width='120'][height='90']").waitFor();
    await image.hover();
    await grip.focus();
    await page.keyboard.press("Enter");
    const form = page.getByRole("form", { name: "Edit image", exact: true });
    await form.waitFor();
    await form.getByRole("button", { name: "Cancel", exact: true }).click();

    const named = body.replace("Diagram,80,60", "Diagram,width=80,height=60");
    await open(page, "resize-named-dimensions", documentBytes(heading, "", named, "crlf"), heading);
    await image.hover();
    await frame.getByRole("button", { name: "Edit image", exact: true }).click();
    await form.getByText("Size, alignment, and caption", { exact: true }).click();
    const width = form.getByLabel("Width (px)", { exact: true });
    const height = form.getByLabel("Height (px)", { exact: true });
    const apply = form.getByRole("button", { name: "Apply image changes", exact: true });
    await width.fill("100");
    assert.equal(await height.inputValue(), "75");
    await apply.click();
    await frame.locator("img[width='100'][height='75']").waitFor();
    const namedEdited = documentBytes(heading, "", named.replace("width=80,height=60", "width=100,height=75"), "crlf");
    assertSaved("resize named dimensions proportionally", namedEdited, await save(page));

    await image.hover();
    await frame.getByRole("button", { name: "Edit image", exact: true }).click();
    await form.getByText("Size, alignment, and caption", { exact: true }).click();
    await width.fill("");
    await height.fill("");
    await apply.click();
    await frame.locator("img:not([width]):not([height])").waitFor();
    const reset = documentBytes(heading, "", named.replace("width=80,height=60,", ""), "crlf");
    assertSaved("reset to intrinsic dimensions", reset, await save(page));
    await open(page, "reopen-reset-figure-size", reset, heading);
    assert.equal((await image.boundingBox()).width, 8);
}

async function auditPrintWidthUnits(page) {
    const heading = "Measure an image in print";
    const data = `data:image/png;base64,${testPng}`;
    const body = `image::${data}[Diagram,80,60,role=detail]\n\nRetain this note.\n`;
    const attributes = ":pdf-page-size: A4\n:pdf-page-margin: [36,36,36,36]\n";
    const original = documentBytes(heading, attributes, body, "crlf");
    await open(page, "figure-print-units", original, heading);
    const frame = preview(page);
    const image = frame.getByRole("img", { name: "Diagram", exact: true });
    const panel = page.getByRole("form", { name: "Edit image", exact: true });
    const width = panel.getByLabel("PDF width", { exact: true });
    const unit = panel.getByRole("combobox", { name: "PDF width unit", exact: true });
    const edit = async () => {
        await image.hover();
        await frame.getByRole("button", { name: "Edit image", exact: true }).click();
        await panel.getByText("Size, alignment, and caption", { exact: true }).click();
    };
    const apply = async () => {
        await panel.getByRole("button", { name: "Apply image changes", exact: true }).click();
        await panel.waitFor({state: "hidden"});
        assert.equal((await image.boundingBox()).width, 80);
    };
    for (const [amount, units, points] of [["40", "mm", 40 * 72 / 25.4], ["50", "%", 261.64], ["25", "vw", 148.82], ["50", "iw", 3]]) {
        await edit();
        await unit.selectOption(units);
        await width.fill(amount);
        await apply();
        const saved = await save(page);
        const expected = documentBytes(heading, attributes, body.replace("role=detail", `role=detail,pdfwidth=${amount}${units}`), "crlf");
        assertSaved(`print width ${amount}${units}`, expected, saved);
        if (url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON) {
            const pdf = await publishedPdf(page);
            const actual = Number(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["tests/pdf_image_width.py"], { input: pdf, encoding: "utf8" }));
            assert(Math.abs(actual - points) < 0.1, `${amount}${units}: expected ${points} pt, saw ${actual} pt`);
        }
        await open(page, `reopen-print-width-${amount}${units === "%" ? "percent" : units}`, saved, heading);
        await edit();
        assert.equal(await width.inputValue(), amount);
        assert.equal(await unit.inputValue(), units);
        await panel.getByRole("button", { name: "Cancel", exact: true }).click();
    }
    await edit();
    await width.fill("");
    await apply();
    assertSaved("reset print figure width", original, await save(page));

    const printWidth = async (label, points) => {
        if (url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON) {
            const pdf = await publishedPdf(page);
            const actual = Number(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["tests/pdf_image_width.py"], { input: pdf, encoding: "utf8" }));
            assert(Math.abs(actual - points) < 0.1, `${label}: expected ${points} pt, saw ${actual} pt`);
        }
    };
    await edit();
    await panel.getByLabel("Print fallback width", { exact: true }).fill("25");
    await apply();
    const legacy = documentBytes(heading, attributes, body.replace("role=detail", "role=detail,scaledwidth=25"), "crlf");
    assertSaved("legacy print width keeps its unitless spelling", legacy, await save(page));
    await printWidth("unitless scaledwidth is a percentage", 130.82);

    await edit();
    await panel.getByLabel("Intrinsic print scale (%)", { exact: true }).fill("50");
    await apply();
    const scaled = Buffer.from(legacy.toString().replace("scaledwidth=25", "scaledwidth=25,scale=50"));
    assertSaved("intrinsic scale coexists with legacy fallback", scaled, await save(page));
    await printWidth("50 percent of the intrinsic figure overrides legacy width", 3);

    const oversized = documentBytes(heading, attributes, body.replace("Diagram,80,60", "Diagram,4096"), "crlf");
    await open(page, "oversize-print-figure", oversized, heading);
    await image.waitFor();
    await printWidth("large screen width is constrained by the PDF content area", 523.28);
}

async function auditPrintWidthReflow(page) {
    const heading = "Measure printed diagram placement";
    const attributes = ":pdf-page-size: A4\n:pdf-page-margin: [36,36,36,36]\n";
    const lead = Array.from({length: 17}, (_, index) => `Installation instruction ${index + 1}.`).join("\n\n");
    const body = `${lead}\n\n.Layout for the guide rail\nimage::data:image/png;base64,${testPng}[Guide rail,80,60]\n\n<<<\n\nEnd of the layout check.\n`;
    const original = documentBytes(heading, attributes, body, "crlf");
    const checkPlacement = async (expectedPage, expectedWidth) => {
        const pdf = await publishedPdf(page);
        const pages = extractPdfText(pdf).split("\f");
        const captionPages = pages.flatMap((text, index) => text.includes("Layout for the guide rail") ? [index] : []);
        assert.deepEqual(captionPages, [expectedPage], "caption page after reflow");
        // Check the draw operation in this same PDF. An unused image resource or
        // a caption stranded on the previous page must not satisfy this test.
        const {images} = imageGeometry(pdf, [8, 6]);
        assert.deepEqual(images.map(([index]) => index), captionPages, "one picture on the caption page");
        const [left, , right] = images[0][1];
        assert(Math.abs(right - left - expectedWidth) < 0.1, `expected a ${expectedWidth} pt printed figure, saw ${right - left} pt`);
        return pages;
    };
    await open(page, "reflow-print-figure", original, heading);
    // The original 80 px width prints at 60 pt. The new width fills A4 less the two 36 pt margins.
    const before = await checkPlacement(0, 60);
    const canvas = preview(page);
    const image = canvas.getByRole("img", { name: "Guide rail", exact: true });
    await image.hover();
    await canvas.getByRole("button", { name: "Edit image", exact: true }).click();
    const form = page.getByRole("form", { name: "Edit image", exact: true });
    await form.getByText("Size, alignment, and caption", { exact: true }).click();
    await form.getByLabel("PDF width unit", { exact: true }).selectOption("%");
    await form.getByLabel("PDF width", { exact: true }).fill("100");
    await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
    assert.equal((await image.boundingBox()).width, 80);
    const expanded = documentBytes(heading, attributes, body.replace("Guide rail,80,60", "Guide rail,80,60,pdfwidth=100%"), "crlf");
    assertSaved("only the print width changed near the page boundary", expanded, await save(page));
    const after = await checkPlacement(1, 523.28);
    assert.match(after[2], /End of the layout check/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the print layout change", original, await save(page));
    assert.deepEqual(await checkPlacement(0, 60), before);
    await open(page, "reopen-reflowed-print-figure", expanded, heading);
    assert.deepEqual(await checkPlacement(1, 523.28), after);
}

async function auditFigureMetadata(page) {
    const heading = "Figure properties";
    const target = `data:image/png;base64,${testPng}`;
    const body = `.Gauge position\nimage::${target}[Gauge,120,90,role=quiet]\n\nimage::${target}[Guide,link=https://example.invalid/guide]\n\nKeep this paragraph.\n`;
    const original = documentBytes(heading, "", body, "crlf");
    const canvas = preview(page);
    await open(page, "figure-metadata", original, heading);
    const figure = canvas.locator(".imageblock").first();
    const linked = canvas.locator(".imageblock").nth(1);
    const form = page.getByRole("form", { name: "Edit image", exact: true });
    const edit = async (target = figure) => {
        await target.press("Alt+Enter");
        await form.getByText("Size, alignment, and caption", { exact: true }).click();
    };
    await edit();
    await form.getByLabel("Custom caption prefix", { exact: true }).check();
    await form.getByLabel("Caption prefix", { exact: true }).fill("Diagram ");
    await form.getByLabel("Decorative image", { exact: true }).check();
    await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
    await form.waitFor({state:"hidden"});
    assert.equal(await figure.locator("img").getAttribute("alt"), "");
    assert.equal(await figure.locator("img").getAttribute("width"), "120");
    await figure.getByText("Diagram Gauge position", {exact:true}).waitFor();
    await edit(linked);
    await form.getByLabel("Open image link in a new tab", { exact: true }).check();
    await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
    await form.waitFor({state:"hidden"});
    assert.equal(await linked.locator("a.image").getAttribute("target"), "_blank");
    const changed = await save(page);
    assert(changed.toString().includes(`image::${target}[\"\",120,90,role=quiet,caption=\"Diagram \"]`));
    await open(page, "figure-metadata-reopened", changed, heading);
    await edit();
    assert(await form.getByLabel("Decorative image", { exact: true }).isChecked());
    assert.equal(await form.getByLabel("Caption prefix", { exact: true }).inputValue(), "Diagram ");
    await form.getByLabel("Custom caption prefix", { exact: true }).uncheck();
    await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
    await figure.getByText("Figure 1. Gauge position", {exact:true}).waitFor();
    assert((await save(page)).toString().endsWith("\r\n\r\nKeep this paragraph.\r\n"));
}

async function auditFigureAnchor(page) {
    const heading = "Figure links";
    const image = `image::data:image/png;base64,${testPng}[Gauge,120,90]`;
    const body = `See <<gauge,Layout>> and xref:gauge[the drawing].\nOpen link:#gauge[the HTML link].\n\n<<<\n\n[[gauge,Original label]]\n.Gauge position\n${image}\n\n----\n<<gauge>>\n----\n`;
    const original = documentBytes(heading, "", body, "crlf");
    await open(page, "figure-anchor", original, heading);
    const canvas = preview(page);
    const figure = canvas.locator(".imageblock");
    const form = page.getByRole("form", { name: "Edit image", exact: true });
    await figure.press("Alt+Enter");
    await form.getByText("Size, alignment, and caption", { exact: true }).click();
    const address = form.getByLabel("Figure anchor", { exact: true });
    assert.equal(await address.inputValue(), "gauge");
    await address.fill("drive-gauge");
    await form.getByRole("button", { name: "Apply image changes", exact: true }).click();
    await form.waitFor({state:"hidden"});
    assert.equal(await figure.getAttribute("id"), "drive-gauge");
    for (const label of ["Layout", "the drawing", "the HTML link"]) {
        assert.equal(await canvas.getByRole("link", { name: label, exact: true }).getAttribute("href"), "#drive-gauge");
    }
    const changed = await save(page);
    const expected = body.replace("<<gauge,Layout>>", "<<drive-gauge,Layout>>")
        .replace("xref:gauge[the drawing]", "xref:drive-gauge[the drawing]")
        .replace("link:#gauge[", "link:#drive-gauge[")
        .replace("[[gauge,", "[[drive-gauge,");
    assertSaved("atomic figure anchor and link rename", documentBytes(heading, "", expected, "crlf"), changed);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo figure anchor and links", original, await save(page));
    await open(page, "figure-anchor-reopened", changed, heading);
    assert.equal(await figure.getAttribute("id"), "drive-gauge");
    assert.equal(await canvas.getByRole("link", { name: "Layout", exact: true }).getAttribute("href"), "#drive-gauge");
    if (url.searchParams.has("pdf-preview") && process.env.PDF_GEOMETRY_PYTHON) {
        const links = pdfNamedLinks(await publishedPdf(page));
        assert.deepEqual(links, [[0, "drive-gauge", 1], [0, "drive-gauge", 1]]);
    }
}

function pdfNamedLinks(pdf) {
    return pdfLinkReport(pdf).links;
}

function pdfLinkReport(pdf) {
    const destinations = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
pdf = PdfReader(io.BytesIO(sys.stdin.buffer.read()))
named = pdf.named_destinations
links = []
urls = []
for page_index, page in enumerate(pdf.pages):
    for reference in page.get("/Annots", []):
        annotation = reference.get_object()
        action = annotation.get("/A") or {}
        target = annotation.get("/Dest") or action.get("/D")
        if isinstance(target, str) and target in named:
            destination = pdf.get_destination_page_number(named[target])
            links.append((page_index, target, destination))
        if action.get("/S") == "/URI":
            urls.append(action.get("/URI"))
print(json.dumps({"links": links, "urls": urls}))`], { input: pdf, encoding: "utf8" });
    return JSON.parse(destinations);
}

async function auditBlockCatalog(page) {
    const heading = "Structured blocks";
    await open(page, "block-catalog", documentBytes(heading, "", "Read first.\n"), heading);
    const frame = preview(page);
    await frame.getByText("Read first.", { exact: true }).click();
    await chooseCommand(page, "insert", "Insert block…");
    const panel = page.getByRole("form", { name: "Insert block", exact: true });
    await panel.getByLabel("Block type", { exact: true }).selectOption({ label: "Sidebar" });
    await panel.getByLabel("Title", { exact: true }).fill("Service note");
    await panel.getByLabel("Text", { exact: true }).fill("Return the spare key.");
    await panel.getByRole("button", { name: "Insert", exact: true }).click();
    await frame.locator(".sidebarblock").getByText("Return the spare key.", { exact: true }).waitFor();
    await chooseCommand(page, "insert", "Insert block…");
    await panel.getByLabel("Block type", { exact: true }).selectOption({ label: "Table" });
    await panel.getByLabel("Columns", { exact: true }).fill("3");
    await panel.getByLabel("Body rows", { exact: true }).fill("2");
    await panel.getByRole("button", { name: "Insert", exact: true }).click();
    const table = frame.locator("table.tableblock");
    await table.waitFor();
    assert.equal(await table.locator("thead th").count(), 3);
    assert.equal(await table.locator("tbody tr").count(), 2);
    const saved = await save(page);
    assert.match(saved.toString(), /\.Service note\n\*\*\*\*\nReturn the spare key\.\n\*\*\*\*/);
    await open(page, "catalog-reset", documentBytes("Reset", "", ""), "Reset");
    await open(page, "catalog-reopened", saved, heading);
    await frame.locator(".sidebarblock").waitFor();
    await table.waitFor();
    assertSaved("catalog-reopened", saved, await save(page));
}

async function auditDisclosure(page) {
    const heading = "Equipment instructions";
    const introduction = "Read the instructions.\n";
    const original = documentBytes(heading, "", introduction, "crlf");
    const canvas = preview(page);
    await open(page, "author-collapsible-block", original, heading);
    await canvas.getByText(introduction.trim(), {exact: true}).click();
    await chooseCommand(page, "insert", "Insert block…");
    const insert = page.getByRole("form", {name: "Insert block", exact: true});
    await insert.getByLabel("Block type", {exact: true}).selectOption({label: "Collapsible block"});
    await insert.getByLabel("Title", {exact: true}).fill("Maintenance details");
    await insert.getByLabel("Text", {exact: true}).fill("Verify the dial.\n\n* Read the gauge\n* Check the housing");
    await insert.getByRole("button", {name: "Insert", exact: true}).click();
    let disclosure = canvas.locator("details[data-source-line]");
    await disclosure.locator("summary").getByText("Maintenance details", {exact: true}).waitFor();
    const text = disclosure.getByText("Verify the dial.", {exact: true});
    assert.equal(await text.isVisible(), false);
    const inserted = await save(page);
    assert.match(inserted.toString(), /\.Maintenance details\r\n\[%collapsible\]\r\n====\r\nVerify the dial\./);
    await disclosure.locator("summary").click();
    await text.waitFor();
    assertSaved("opening disclosure content in the editor leaves the published setting intact", inserted, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        assert.match((await publishedPages(page)).join("\n"), /Verify the dial\.[\s\S]*Read the gauge/);
    }

    const body = 'Read first.\n\n[[more-details]]\n.Recheck *the gauge*\n[.work-steps,options="collapsible,keep",custom="a,b"]\n====\nVerify the dial.  \n\n* Keep this list\n====\n\nKeep this paragraph.\n';
    const loaded = documentBytes(heading, "", body, "crlf");
    const expanded = documentBytes(heading, "", body.replace('custom="a,b"]\n====', 'custom="a,b"]\n[%open]\n===='), "crlf");
    await open(page, "format-collapsible-block", loaded, heading);
    disclosure = canvas.locator("details#more-details");
    const openProperties = async () => {
        await disclosure.locator("summary").hover();
        await canvas.getByRole("button", {name: "Edit collapsible block", exact: true}).click();
        return page.getByRole("form", {name: "Block properties", exact: true});
    };
    await disclosure.locator("summary").press("Alt+Enter");
    let properties = page.getByRole("form", {name: "Block properties", exact: true});
    const initiallyOpen = properties.getByLabel("Start expanded in HTML", {exact: true});
    assert.equal(await initiallyOpen.isChecked(), false);
    await initiallyOpen.check();
    await initiallyOpen.press("Escape");
    await properties.waitFor({state: "hidden"});
    assertSaved("cancel the starting state", loaded, await save(page));
    properties = await openProperties();
    await initiallyOpen.check();
    await properties.getByRole("button", {name: "Apply block properties", exact: true}).click();
    await properties.waitFor({state: "hidden"});
    await disclosure.locator("[contenteditable]", {hasText: "Verify the dial."}).waitFor();
    assertSaved("start expanded while preserving every other property", expanded, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the initial disclosure state", loaded, await save(page));
    await open(page, "reopen-expanded-disclosure", expanded, heading);
    assert.equal(await disclosure.evaluate(element => element.open), true);
    properties = await openProperties();
    await properties.getByLabel("Collapsible in HTML", {exact: true}).uncheck();
    await properties.getByRole("button", {name: "Apply block properties", exact: true}).click();
    const normal = documentBytes(heading, "", body.replace('options="collapsible,keep"', 'options="keep"'), "crlf");
    await canvas.locator("div.exampleblock#more-details").getByText("Verify the dial.", {exact: true}).waitFor();
    assertSaved("turn off disclosure while keeping all children and metadata", normal, await save(page));
}

async function auditDisclosureParagraph(page) {
    const heading = "Gauge instructions";
    const body = 'Read first.\n\n.More details\n[example%collapsible,role=pilot,custom="a,b"]\nMeasure the *air pressure* +\nRecord the result.  \n\nKeep this paragraph.\n';
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace("air pressure", "line pressure"), "crlf");
    const canvas = preview(page);
    await open(page, "collapsible-paragraph", original, heading);
    const disclosure = canvas.locator("details.pilot");
    await disclosure.locator("summary").click();
    const paragraph = disclosure.locator(".content[contenteditable='true']");
    assert(await selectText(paragraph, "air pressure", true));
    await page.keyboard.insertText("line pressure");
    assertSaved("edit the disclosed phrase and preserve its syntax and break", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the wording inside the disclosure", original, await save(page));
    await open(page, "reopen-a-collapsible-paragraph", revised, heading);
    assert.equal(await disclosure.evaluate(element => element.open), false);
    await disclosure.locator("summary").click();
    await disclosure.locator("strong").getByText("line pressure", {exact: true}).waitFor();
    assert.equal(await paragraph.locator("br").count(), 1);
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Measure the line pressure\s*\n\s*Record the result\./);
    }
}

async function auditSplitDisclosure(page) {
    const heading = "Gauge instructions";
    const attributes = '[[inside]]\n.More details\n[example%collapsible,role=pilot,custom="a,b"]\n';
    const body = `Read first.\n\n${attributes}Bring a gauge. Inspect the *housing*.  \n\nKeep this paragraph.\n`;
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace(
        "Bring a gauge. Inspect the *housing*.  \n",
        "====\nBring a gauge.\n\nInspect the *housing*.  \n====\n"), "crlf");
    const canvas = preview(page);
    await open(page, "split-a-single-paragraph-disclosure", original, heading);
    const disclosure = canvas.locator("details#inside");
    await disclosure.locator("summary").click();
    assert(await selectText(disclosure.locator(".content[contenteditable='true']"), "Bring a gauge.", false));
    await page.keyboard.press("Enter");
    const paragraphs = disclosure.locator(".content > .paragraph > p");
    await paragraphs.nth(1).waitFor();
    assert.deepEqual(await paragraphs.allTextContents(), ["Bring a gauge.", "Inspect the housing."]);
    assert(await paragraphs.nth(1).evaluate(element => element.ownerDocument.activeElement === element));
    assertSaved("split one paragraph into two within the disclosure", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the entire internal split", original, await save(page));
    await open(page, "reopen-the-split-disclosure", revised, heading);
    assert.equal(await disclosure.evaluate(element => element.open), false);
    await disclosure.locator("summary").click();
    await paragraphs.nth(1).locator("strong").getByText("housing", {exact: true}).waitFor();
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Bring a gauge\.\s*\n\s*Inspect the housing\./);
    }
}

async function auditContinueDisclosure(page) {
    const heading = "Gauge instructions";
    const attributes = '[[inside]]\n.More details\n[example%collapsible,role=pilot]\n';
    const body = `Read first.\n\n${attributes}Bring a *gauge*.  \n\nKeep this paragraph.\n`;
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace(
        "Bring a *gauge*.  \n", "====\nBring a *gauge*.  \n\nInspect the housing.\n====\n"), "crlf");
    const canvas = preview(page);
    await open(page, "continue-a-simple-disclosure", original, heading);
    const disclosure = canvas.locator("details#inside");
    await disclosure.locator("summary").click();
    assert(await selectText(disclosure.locator(".content[contenteditable='true']"), ".", false));
    await page.keyboard.press("Enter");
    assertSaved("starting an empty paragraph preserves the original AsciiDoc", original, await save(page));
    assert(await selectText(disclosure.locator(".content[contenteditable='true']"), ".", false));
    await page.keyboard.press("Enter");
    await page.keyboard.type("Inspect the housing.");
    const paragraphs = disclosure.locator(".content > .paragraph > p");
    await paragraphs.nth(1).getByText("Inspect the housing.", { exact: true }).waitFor();
    assert.deepEqual(await paragraphs.allTextContents(), ["Bring a gauge.", "Inspect the housing."]);
    assertSaved("write the new paragraph inside the original disclosure", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the added paragraph", original, await save(page));
    await open(page, "reopen-the-continued-disclosure", revised, heading);
    await disclosure.locator("summary").click();
    await paragraphs.nth(1).getByText("Inspect the housing.", { exact: true }).waitFor();
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Bring a gauge\.\s*\n\s*Inspect the housing\./);
    }
}

async function auditSplitStyledDisclosure(page) {
    const heading = "Gauge instructions";
    const body = "[[inside]]\n.More details\n[example%collapsible]\nBring the *gauge and hose*.  \n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace(
        "Bring the *gauge and hose*.  \n", "====\nBring the *gauge*\n\n*and hose*.  \n====\n"), "crlf");
    const canvas = preview(page);
    await open(page, "split-bold-text-inside-simple-disclosure", original, heading);
    const disclosure = canvas.locator("details#inside");
    await disclosure.locator("summary").click();
    assert(await selectText(disclosure.locator(".content > strong"), "gauge", false));
    await page.keyboard.press("Enter");
    const paragraphs = disclosure.locator(".content > .paragraph > p");
    await paragraphs.nth(1).locator("strong").getByText("and hose", { exact: true }).waitFor();
    assert.deepEqual(await paragraphs.locator("strong").allTextContents(), ["gauge", "and hose"]);
    assertSaved("split bold words without dropping their formatting", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the split inside bold text", original, await save(page));
    await open(page, "reopen-split-bold-text", revised, heading);
    await disclosure.locator("summary").click();
    assert.deepEqual(await paragraphs.locator("strong").allTextContents(), ["gauge", "and hose"]);
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Bring the gauge\s*\n\s*and hose\./);
    }
}

async function auditPrependDisclosure(page) {
    const heading = "Gauge instructions";
    const body = "Read first.\n\n[[inside]]\n.More details\n[example%collapsible]\nBring a *gauge*.  \n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace(
        "Bring a *gauge*.  \n", "====\nFind the housing.\n\nBring a *gauge*.  \n====\n"), "crlf");
    const canvas = preview(page);
    await open(page, "prepend-a-simple-disclosure", original, heading);
    const disclosure = canvas.locator("details#inside");
    await disclosure.locator("summary").click();
    assert(await selectText(disclosure.locator(".content[contenteditable='true']"), "Bring", true));
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("Enter");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.type("Find the housing.");
    const paragraphs = disclosure.locator(".content > .paragraph > p");
    await paragraphs.first().getByText("Find the housing.", { exact: true }).waitFor();
    assert.deepEqual(await paragraphs.allTextContents(), ["Find the housing.", "Bring a gauge."]);
    assertSaved("prepend a paragraph without rewriting the existing example", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the added first paragraph", original, await save(page));
    await open(page, "reopen-prepended-disclosure", revised, heading);
    await disclosure.locator("summary").click();
    await paragraphs.nth(1).locator("strong").getByText("gauge", { exact: true }).waitFor();
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Find the housing\.\s*\n\s*Bring a gauge\./);
    }
}

async function auditSplitStyleInParagraph(page) {
    const heading = "Gauge instructions";
    const body = "[[check-first]]\nRead the _pressure settings_ and keep the `README` nearby.  \n\nRead this next.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace(
        "Read the _pressure settings_ and keep the `README` nearby.  \n",
        "Read the _pressure_\n\n_settings_ and keep the `README` nearby.  \n"), "crlf");
    const canvas = preview(page);
    await open(page, "split-italic-text-in-a-paragraph", original, heading);
    const paragraphs = canvas.locator("#content .paragraph > p");
    assert(await selectText(paragraphs.first().locator("em"), "pressure", false));
    await page.keyboard.press("Enter");
    await paragraphs.nth(1).locator("em").getByText("settings", { exact: true }).waitFor();
    assert.deepEqual(await paragraphs.locator("em").allTextContents(), ["pressure", "settings"]);
    assert.equal(await paragraphs.nth(1).locator("code").textContent(), "README");
    assert.equal(await canvas.locator("#check-first .paragraph, .paragraph#check-first").count(), 1);
    assertSaved("split the formatted paragraph and keep its destination and trailing spaces", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the original italic phrase and its paragraph boundary", original, await save(page));
    await open(page, "reopen-split-italic-text", revised, heading);
    assert.deepEqual(await paragraphs.locator("em").allTextContents(), ["pressure", "settings"]);
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Read the pressure\s*\n\s*settings and keep the README nearby\./);
    }
}

async function auditJoinProseWithKeyboard(page) {
    const heading = "Gauge instructions";
    const body = "Read the *gauge*.\n  \nRecord the `reading`.  \n\n[#protected]\nKeep this destination.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const joined = documentBytes(heading, "", body.replace(".\n  \nRecord", ".\nRecord"), "crlf");
    const canvas = preview(page);
    for (const [command, index, boundary] of [["Backspace", 1, "start"], ["Delete", 0, "end"]]) {
        await open(page, `join-prose-with-${command.toLowerCase()}`, original, heading);
        const paragraphs = canvas.locator("#content .paragraph > p");
        if (boundary === "start") {
            assert(await selectText(paragraphs.nth(index), "Record", true));
            await page.keyboard.press("ArrowLeft");
        } else {
            assert(await selectText(paragraphs.nth(index), ".", false));
        }
        await page.keyboard.press(command);
        await paragraphs.first().locator("code").getByText("reading", {exact: true}).waitFor();
        assert.deepEqual(await paragraphs.first().locator("strong").allTextContents(), ["gauge"]);
        assert.equal(await paragraphs.count(), 2);
        const leftOfCaret = await paragraphs.first().evaluate(paragraph => {
            const range = paragraph.ownerDocument.createRange();
            const caret = paragraph.ownerDocument.getSelection().getRangeAt(0);
            range.selectNodeContents(paragraph);
            range.setEnd(caret.startContainer, caret.startOffset);
            return range.toString();
        });
        assert.equal(leftOfCaret.trim(), "Read the gauge.");
        assertSaved("only the blank separator was removed", joined, await save(page));
        await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
        assertSaved("restore both original paragraphs with one Undo", original, await save(page));
    }
    await open(page, "reopen-joined-prose", joined, heading);
    const protectedParagraph = canvas.locator(".paragraph#protected > p");
    assert(await selectText(protectedParagraph, "Keep", true));
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("Backspace");
    assertSaved("a separate destination keeps its paragraph", joined, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Read the gauge\. Record the reading\./);
    }
}

async function auditSoftPaddingBeforeHardBreak(page) {
    const heading = "Gauge instructions";
    const body = "Read the *gauge* and inspect the \nremaining parts. +\nWrite the result in the `log`.\n\nKeep this destination.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace("remaining parts", "remaining valves"), "crlf");
    const canvas = preview(page);
    await open(page, "edit-a-soft-wrap-before-an-authored-break", original, heading);
    const paragraph = canvas.locator("#content .paragraph > p").first();
    assert.equal(await paragraph.locator("br").count(), 1);
    assert(await selectText(paragraph, "parts", true), "the padded paragraph is read-only");
    await page.keyboard.insertText("valves");
    assertSaved("the initial soft wrap keeps its space before the separate hard break", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the original wording, padding and hard break", original, await save(page));
    await open(page, "reopen-a-soft-wrap-before-an-authored-break", revised, heading);
    assert(await selectText(paragraph, "valves", true));
    assert.equal(await paragraph.locator("br").count(), 1);
    assert.equal(await paragraph.locator("code").textContent(), "log");
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /inspect the remaining valves\.\s*\n\s*Write the result/);
    }
}

async function auditEscapedAttributeProse(page) {
    const heading = "Gauge instructions";
    const attributes = ":edition: Shipping edition\n:revision: Release 2\n:region: North\n";
    const body = "Read \\{edition}, {revision\\}, and *\\{region\\}*. Keep the same notation.  \n\nUnaffected.\n";
    const original = documentBytes(heading, attributes, body, "crlf");
    const revised = documentBytes(heading, attributes, body.replace("same notation", "literal notation"), "crlf");
    const canvas = preview(page);
    await open(page, "edit-around-an-escaped-attribute", original, heading);
    const paragraph = canvas.locator("#content .paragraph > p").first();
    assert.match(await paragraph.textContent(), /Read \{edition\}, \{revision\}, and \{region\}\./);
    assert(await selectText(paragraph, "same notation", true), "the escaped attribute made the whole paragraph read-only");
    await page.keyboard.insertText("literal notation");
    assertSaved("all three original escape spellings survive editing the surrounding sentence", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the changed wording", original, await save(page));
    await open(page, "reopen-escaped-attribute-prose", revised, heading);
    await paragraph.locator("strong").getByText("{region}", {exact: true}).waitFor();
    assert(await selectText(paragraph, "literal notation", true));
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Read \{edition\}, \{revision\}, and \{region\}\. Keep the literal notation\./);
    }
}

async function auditPaddedUnconstrainedCode(page) {
    const heading = "Gauge instructions";
    const body = 'Select the ``align="center"`` property or ``*.^``. \nKeep the ``.role+target`` option unchanged.  \n\nUnaffected.\n';
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace("option unchanged", "setting unchanged"), "crlf");
    const canvas = preview(page);
    await open(page, "edit-padded-prose-with-code-spans", original, heading);
    const paragraph = canvas.locator("#content .paragraph > p").first();
    assert.deepEqual(await paragraph.locator("code").allTextContents(), ['align="center"', "*.^", ".role+target"]);
    assert(await selectText(paragraph, "option", true), "padded prose with double-backtick code is read-only");
    await page.keyboard.insertText("setting");
    assertSaved("the two-backtick delimiters and whitespace survive the prose edit", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the original prose", original, await save(page));
    await open(page, "reopen-padded-prose-with-code-spans", revised, heading);
    assert(await selectText(paragraph, "setting", true));
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /align="center"[\s\S]*\.role\+target\s+setting unchanged/);
    }
}

async function auditStyledTextAfterComment(page) {
    const heading = "Gauge instructions";
    const body = "// Keep this attached comment.  \n`*_read the gauge_*` & ``**__inspect__**``ion steps remain visible.\n\nUnaffected.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace("steps remain", "checks remain"), "crlf");
    const canvas = preview(page);
    await open(page, "edit-styled-text-after-a-source-comment", original, heading);
    const paragraph = canvas.locator("#content .paragraph > p").first();
    assert.deepEqual(await paragraph.locator("code strong em").allTextContents(), ["read the gauge", "inspect"]);
    assert(await selectText(paragraph, "steps", true), "a preceding line comment made the styled paragraph read-only");
    await page.keyboard.insertText("checks");
    assertSaved("the comment and nested inline delimiters are preserved exactly", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo only the changed word", original, await save(page));
    await open(page, "reopen-styled-text-after-a-source-comment", revised, heading);
    assert(await selectText(paragraph, "checks", true));
    assert.deepEqual(await paragraph.locator("code strong em").allTextContents(), ["read the gauge", "inspect"]);
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /read the gauge\s*&\s*inspection checks remain visible\./);
        assert.doesNotMatch(printed, /attached comment/);
    }
}

async function auditStructuredBlocksAfterComments(page) {
    const heading = "Gauge instructions";
    const body = `// Keep this artwork note.  \nimage::data:image/png;base64,${testPng}[Pressure dial,8,6]\n\n// Keep this safety note.\nNOTE: Inspect the regulator.\n\n// Keep this contents note.\ntoc::[]\n\n== Measurements\n\nKeep this destination.\n`;
    const original = documentBytes(heading, ":toc: macro\n", body, "crlf");
    const revised = documentBytes(heading, ":toc: macro\n", body.replace("[Pressure dial,", "[Gauge face,")
        .replace("Inspect the regulator", "Inspect the valve"), "crlf");
    const canvas = preview(page);
    await open(page, "edit-structured-blocks-after-line-comments", original, heading);
    const image = canvas.getByRole("img", {name: "Pressure dial", exact: true});
    await image.hover();
    await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
    const form = page.getByRole("form", {name: "Edit image", exact: true});
    assert.equal(await form.getByLabel("Description", {exact: true}).inputValue(), "Pressure dial");
    await page.keyboard.press("Escape");
    assertSaved("cancel leaves the image and its adjacent line comment untouched", original, await save(page));
    await image.hover();
    await canvas.getByRole("button", {name: "Edit image", exact: true}).click();
    await form.getByLabel("Description", {exact: true}).fill("Gauge face");
    await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
    const note = canvas.locator(".admonitionblock.note .content");
    assert(await selectText(note, "regulator", true));
    await page.keyboard.insertText("valve");
    await canvas.locator("#toc").getByRole("link", {name: "Measurements", exact: true}).waitFor();
    assertSaved("editing the image and note retains all adjacent comments and the native TOC", revised, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the two independent changes", original, await save(page));
    await open(page, "reopen-structured-blocks-after-line-comments", revised, heading);
    await canvas.getByRole("img", {name: "Gauge face", exact: true}).waitFor();
    await note.getByText("Inspect the valve.", {exact: true}).waitFor();
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Inspect the valve\./);
        assert.match(printed, /Measurements/);
        assert.doesNotMatch(printed, /Keep this .* note|image::/);
    }
}

async function auditLiteralParagraphs(page) {
    const heading = "Writing examples";
    const original = documentBytes(heading, "", "Read first.\n", "crlf");
    const examples = ["// draft", "NOTE: check", "3. checking", "a. step", "toc::[]", "== text"];
    const canvas = preview(page);
    await open(page, "write-examples", original, heading);
    await canvas.getByText("Read first.", {exact: true}).click();
    await chooseCommand(page, "insert", "Insert block…");
    const form = page.getByRole("form", {name: "Insert block", exact: true});
    await form.getByLabel("Block type", {exact: true}).selectOption({label: "Paragraph"});
    await form.getByLabel("Text", {exact: true}).fill(examples.join("\n\n"));
    await form.getByRole("button", {name: "Insert", exact: true}).click();
    const check = async () => {
        const paragraphs = canvas.locator(".paragraph > p");
        assert.deepEqual(await paragraphs.allTextContents(), ["Read first.", ...examples]);
        assert(await paragraphs.evaluateAll(nodes => nodes.every(node => node.isContentEditable)));
        assert.equal(await canvas.locator("#toc, .olist, .admonitionblock, h2").count(), 0);
    };
    await check();
    const saved = await save(page);
    assert(saved.toString().startsWith(original.toString()));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo literal paragraphs", original, await save(page));
    await open(page, "reopen-examples", saved, heading);
    await check();
    assertSaved("literal prose reopens unchanged", saved, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        for (const example of examples) assert(printed.includes(example), printed);
    }
}

async function auditTextStyles(page) {
    const heading = "Text styles";
    const original = "Dimensions and status.\n\nKeep this paragraph.\n";
    await open(page, "text-styles", documentBytes(heading, "", original), heading);
    const frame = preview(page);
    const paragraph = frame.locator(".paragraph p").first();
    const expander = page.getByTitle("More text styles", { exact: true });
    assert(await selectText(paragraph, "Dimensions", true));
    await expander.click();
    await page.getByRole("button", { name: "Underline", exact: true }).click();
    await paragraph.locator("u, span.underline").waitFor();
    assert.equal(await expander.evaluate(summary => summary.parentElement.open), false);
    assert(await selectText(paragraph, "status", true));
    await expander.click();
    await page.getByRole("button", { name: "Highlight", exact: true }).click();
    await paragraph.locator("mark").waitFor();
    const saved = await save(page);
    assert.match(saved.toString(), /\[\.underline\]##Dimensions## and ##status##\./);
    await open(page, "styles-reset", documentBytes("Reset", "", ""), "Reset");
    await open(page, "styles-reopened", saved, heading);
    await paragraph.locator("span.underline").waitFor();
    await paragraph.locator("mark").waitFor();
    assertSaved("styles-reopened", saved, await save(page));
}

async function auditMoveSection(page) {
    const heading = "Section order";
    const first = "[[before]]\n== Before\n\nFirst body.\n\n";
    const second = "[[adjust]]\n== Adjust\n\nSecond body.\n\n=== Child\n\nKeep the child.\n";
    const original = documentBytes(heading, ":toc:\n", first + second);
    await open(page, "move-section", original, heading);
    const frame = preview(page);
    await frame.getByRole("heading", { name: "Adjust", exact: true }).click();
    await page.getByRole("button", { name: "Move section up", exact: true }).click();
    const moved = (await save(page)).toString();
    assert(moved.indexOf("== Adjust") < moved.indexOf("== Before"), "selected section did not move above its sibling");
    assert.match(moved, /\[\[adjust\]\]\n== Adjust\n\nSecond body\.\n\n=== Child\n\nKeep the child\./);
    assert.match(moved, /\[\[before\]\]\n== Before\n\nFirst body\./);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-section-move", original, await save(page));
}

async function auditDuplicateBlocks(page) {
    const heading = "Equipment checks";
    const paragraph = ".Calibration\n[.lead]\nReview the *control panel* before proceeding.";
    const protectedBlock = "[#reading]\nRecord the pressure.";
    const body = `${paragraph}\n\n${protectedBlock}\n\nSee <<reading>>.\n`;
    const bytes = text => documentBytes(heading, "", text, "crlf");
    const original = bytes(body);
    const copiedBody = body.replace(paragraph, `${paragraph}\n\n${paragraph}`);
    const copied = bytes(copiedBody);
    const canvas = preview(page);
    const note = canvas.getByText("Review the control panel before proceeding.", {exact: true});
    const context = page.getByRole("toolbar", {name: "This block", exact: true});
    const duplicate = async (target) => {
        await target.click();
        const summary = context.getByText("Organize block", {exact: true});
        if (!(await summary.evaluate(element => element.parentElement.open))) {
            await summary.click();
        }
        await context.getByRole("button", {name: "Duplicate block", exact: true}).click();
    };
    await open(page, "duplicate-a-block", original, heading);
    await duplicate(note);
    assert.equal(await note.count(), 2);
    assert(await note.last().evaluate(element => element === element.ownerDocument.activeElement));
    assertSaved("copy block title, role, inline style and exact CRLF", copied, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the entire duplicate", original, await save(page));
    await page.getByTitle("Redo (ctrl+shift+Z)", {exact: true}).click();
    await open(page, "reopen-duplicate-block", copied, heading);
    assert(await selectText(note.last().locator("strong"), "control panel", true));
    await page.keyboard.insertText("backup panel");
    const reviewed = bytes(copiedBody.replace(`${paragraph}\n\n${paragraph}`,
        `${paragraph}\n\n${paragraph.replace("control panel", "backup panel")}`));
    assertSaved("edit the copied instance, retaining the original block", reviewed, await save(page));
    await duplicate(canvas.getByText("Record the pressure.", {exact: true}));
    await page.getByText("This would duplicate the link target “reading”.", {exact: true}).waitFor();
    assertSaved("preserve an existing bookmark when its block cannot be duplicated as written", reviewed, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Review the control panel before proceeding/);
        assert.match(printed, /Review the backup panel before proceeding/);
    }
}

async function auditClearFormatting(page) {
    const heading = "Clear formatting";
    const source = documentBytes(heading, "", "Read *bold* _emphasis_ and `code` beside #highlight# and link:guide.html[the guide].\n");
    const frame = preview(page);
    await open(page, "clear-formatting", source, heading);
    const paragraph = frame.locator(".paragraph p");
    await paragraph.evaluate((element) => {
        element.focus();
        const document = element.ownerDocument;
        const range = document.createRange();
        range.selectNodeContents(element);
        document.getSelection().removeAllRanges();
        document.getSelection().addRange(range);
    });
    await page.getByTitle("More text styles", { exact: true }).click();
    // The document's title, which Outline lists, has the same name.
    await page.getByRole("toolbar", { name: "Formatting", exact: true })
        .getByRole("button", { name: "Clear formatting", exact: true }).click();
    assert.equal(await paragraph.locator("strong, em, code, mark").count(), 0);
    await paragraph.getByRole("link", { name: "the guide", exact: true }).waitFor();
    assertSaved("clear-mixed-formatting", documentBytes(heading, "", "Read bold emphasis and code beside highlight and link:guide.html[the guide].\n"), await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-clear-mixed-formatting", source, await save(page));
}

async function auditClearPartialFormatting(page) {
    const heading = "Clear selected formatting";
    const body = "A *abcdef* omega.\n\n*before* link:guide.html[_inside_ *deep*] *after*.\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body);
    const canvas = preview(page);
    const first = canvas.locator(".paragraph p").nth(0);
    const second = canvas.locator(".paragraph p").nth(1);
    const clear = async () => {
        const command = page.getByRole("button", { name: "Clear formatting", exact: true });
        if (!(await command.isVisible())) {
            await page.getByTitle("More text styles", { exact: true }).click();
        }
        await command.click();
    };
    await open(page, "clear-partial", original, heading);
    assert(await selectText(first, "cd", true));
    await clear();
    const partial = documentBytes(heading, "", body.replace("*abcdef*", "**ab**cd**ef**"));
    assertSaved("clear-middle-of-bold-word", partial, await save(page));
    await open(page, "clear-middle-reopened", partial, heading);
    assert.deepEqual(await first.locator("strong").allTextContents(), ["ab", "ef"]);
    await second.evaluate((paragraph) => {
        paragraph.focus();
        const document = paragraph.ownerDocument;
        const range = document.createRange();
        range.setStart(paragraph.querySelector("strong").firstChild, 4);
        range.setEnd(paragraph.querySelector("a em").firstChild, 4);
        const selection = document.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
    });
    await clear();
    const crossed = await save(page);
    assertSaved("clear-across-link-boundary", Buffer.from(partial.toString().replace(
        "*before* link:guide.html[_inside_ *deep*]", "**befo**re link:guide.html[insi__de__ *deep*]",
    )), crossed);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-clear-across-link-boundary", partial, await save(page));
    await open(page, "clear-link-reopened", crossed, heading);
    const link = second.getByRole("link", { name: "inside deep", exact: true });
    assert.equal(await link.getAttribute("href"), "guide.html");
    assert.equal(await link.locator("em").textContent(), "de");
    assert(await selectText(link, "insi", true), "The reopened link label should still be editable");
    await page.keyboard.insertText("outsi");
    assertSaved("edit-partially-cleared-link-after-reopen", Buffer.from(crossed.toString().replace("insi__de__", "outsi__de__")), await save(page));
}

async function auditClearFormattingAcrossBlocks(page) {
    const heading = "Clear formatting across paragraphs";
    const attributes = ":part: rotor\n";
    const original = documentBytes(heading, attributes,
        "*Start here* and read.\n\n[.lead]\nThe _{part}_ uses link:guide.html[*this guide*].\n\nEnd at `torque setting`.\n\nKeep *this* paragraph.\n", "crlf");
    const expected = documentBytes(heading, attributes,
        "**Start** here and read.\n\n[.lead]\nThe {part} uses link:guide.html[this guide].\n\nEnd at torque`` setting``.\n\nKeep *this* paragraph.\n", "crlf");
    await open(page, "clear-formatting-across-blocks", original, heading);
    const p = preview(page).locator(".paragraph p");
    await dragBetweenText(page, p.first().locator("strong"), 5, p.nth(2).locator("code"), 6);
    await page.getByTitle("More text styles", { exact: true }).click();
    assert.match(await p.first().evaluate((element) => element.ownerDocument.getSelection().getRangeAt(0).toString()), /here and read\.[\s\S]*torque/);
    await page.getByRole("button", { name: "Clear formatting", exact: true }).click();
    const changed = await save(page);
    assertSaved("one clear across three blocks", expected, changed);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("one undo across three blocks", original, await save(page));
    await open(page, "clear-formatting-across-blocks-reopened", changed, heading);
    assert.deepEqual(await p.locator("strong").allTextContents(), ["Start", "this"]);
    assert.equal(await p.getByRole("link", { name: "this guide" }).getAttribute("href"), "guide.html");
}

async function auditKeyboardSelectionAcrossBlocks(page) {
    const heading = "Keyboard selection";
    const original = documentBytes(heading, "", "Paragraph one.\n\n*Paragraph* two.\n");
    await open(page, "keyboard-cross-block-selection", original, heading);
    const first = preview(page).locator(".paragraph p").first();
    const selection = () => first.evaluate(element => {
        const selected = element.ownerDocument.getSelection();
        return { text: selected.getRangeAt(0).toString().trim(), collapsed: selected.isCollapsed };
    });
    assert(await selectText(first, "one.", false));
    await page.keyboard.press("Shift+ArrowRight");
    assert.equal((await selection()).text, "P");
    await page.keyboard.press("Shift+ArrowRight");
    assert.equal((await selection()).text, "Pa");
    await page.keyboard.press("Shift+ArrowLeft");
    assert.equal((await selection()).text, "P");
    await page.keyboard.press("Shift+ArrowLeft");
    assert.equal((await selection()).text, "");
    await page.keyboard.press("Shift+ArrowLeft");
    assert.equal((await selection()).text, ".");
    assertSaved("keyboard selection leaves document bytes intact", original, await save(page));
}

async function auditKeyboardSelectionVertically(page) {
    const heading = "Keyboard line selection";
    const original = documentBytes(heading, "", "[.fixed]\nFirst line here +\nSecond line here\n\n[.fixed]\nThird line here +\nFourth line here\n\nLeave this paragraph alone.\n");
    await open(page, "keyboard-line-selection", original, heading);
    const paragraphs = preview(page).locator(".paragraph p");
    const first = paragraphs.first();
    assert(await selectText(first, "First", false));
    const selection = () => first.evaluate(element => {
        const selected = element.ownerDocument.getSelection();
        return { anchor: selected.anchorNode?.textContent, anchorOffset: selected.anchorOffset,
            focus: selected.focusNode?.textContent, focusOffset: selected.focusOffset,
            collapsed: selected.isCollapsed };
    });
    const start = await selection();
    await page.keyboard.press("Shift+ArrowDown");
    assert.match((await selection()).focus, /Second line here/);
    await page.keyboard.press("Shift+ArrowDown");
    const crossed = await selection();
    assert.equal(crossed.anchor, start.anchor);
    assert.equal(crossed.anchorOffset, start.anchorOffset);
    assert.match(crossed.focus, /Third line here/);
    assert(crossed.focusOffset > 0);
    await page.keyboard.press("Shift+ArrowDown");
    assert.match((await selection()).focus, /Fourth line here/);
    await page.keyboard.press("Shift+ArrowUp");
    assert.match((await selection()).focus, /Third line here/);
    await page.keyboard.press("Shift+ArrowUp");
    assert.match((await selection()).focus, /Second line here/);
    assert.equal((await selection()).anchorOffset, start.anchorOffset);
    assertSaved("vertical keyboard selection leaves document bytes intact", original, await save(page));
}

async function auditParagraphProperties(page) {
    const heading = "Paragraph properties";
    const original = documentBytes(heading, "", "Intro.\n\n[.wide]\nFirst line\nSecond line\n\nKeep this paragraph.\n", "crlf");
    const target = preview(page).locator(".paragraph.wide p");
    const form = page.getByRole("form", { name: "Paragraph properties", exact: true });
    // The document's title, which Outline lists, has the same name.
    const openProperties = () => page.getByRole("toolbar", { name: "This block", exact: true })
        .getByRole("button", { name: "Paragraph properties", exact: true }).click();
    await open(page, "paragraph-properties", original, heading);
    await target.click();
    await openProperties();
    await form.getByLabel("Paragraph style", { exact: true }).selectOption("lead");
    await form.getByLabel("Alignment", { exact: true }).selectOption("right");
    await form.getByLabel("Keep every line break", { exact: true }).check();
    await form.getByRole("button", { name: "Apply paragraph properties", exact: true }).click();
    await target.locator("br").waitFor({ state: "attached" });
    assert.match(await target.locator("..").getAttribute("class"), /\blead\b/);
    assert.match(await target.locator("..").getAttribute("class"), /\btext-right\b/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-paragraph-properties", original, await save(page));
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    const styled = await save(page);
    assert(styled.toString().includes("\r\nFirst line\r\nSecond line\r\n\r\nKeep this paragraph.\r\n"));
    await open(page, "paragraph-properties-reopened", styled, heading);
    assert(await selectText(target, "Second line", false));
    await page.keyboard.insertText(" revised");
    assertSaved("edit-hardbreaks-paragraph", Buffer.from(styled.toString().replace("Second line", "Second line revised")), await save(page));

    const literalSource = documentBytes(heading, "", "Intro.\n\nLiteral example\nSecond literal line\n\nKeep this paragraph.\n");
    const literal = preview(page).locator(".literalblock pre");
    await open(page, "paragraph-literal", literalSource, heading);
    await preview(page).getByText("Literal example Second literal line", { exact: true }).click();
    await openProperties();
    await form.getByLabel("Paragraph style", { exact: true }).selectOption("literal");
    await form.getByRole("button", { name: "Apply paragraph properties", exact: true }).click();
    await literal.waitFor();
    const indented = await save(page);
    assert.match(indented.toString(), /\n +Literal example\n +Second literal line\n\nKeep this paragraph/);
    await open(page, "paragraph-literal-reopened", indented, heading);
    await literal.click();
    await openProperties();
    assert.equal(await form.getByLabel("Paragraph style", { exact: true }).inputValue(), "literal");
    await form.getByLabel("Paragraph style", { exact: true }).selectOption("ordinary");
    await form.getByRole("button", { name: "Apply paragraph properties", exact: true }).click();
    assertSaved("reset-literal-paragraph", literalSource, await save(page));
}

async function auditDeletePageBreak(page) {
    const heading = "Break removal";
    const original = documentBytes(heading, "", "First paragraph.\n\n<<<\n\nSecond paragraph.\n");
    await open(page, "delete-page-break", original, heading);
    const frame = preview(page);
    await frame.locator('[data-edit-break="page"]').hover();
    await frame.getByRole("button", { name: "Delete block", exact: true }).click();
    await frame.locator('[data-edit-break="page"]').waitFor({ state: "detached" });
    const saved = await save(page);
    assert.match(saved.toString(), /First paragraph\.\n\nSecond paragraph\./);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-page-break-removal", original, await save(page));
}

async function auditPageBreakStyle(page) {
    const heading = "Orientation change";
    const body = "Portrait paragraph.\n\n[.keep]\n<<<\n\nLandscape paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const canvas = preview(page);
    const pageBreak = canvas.locator('[data-edit-break="page"]');
    const form = page.getByRole("form", { name: "Page break properties", exact: true });
    const openOrientation = async () => {
        await pageBreak.click();
        await page.getByRole("button", { name: "Page break properties", exact: true }).click();
    };
    await open(page, "page-break-orientation", original, heading);
    await openOrientation();
    assert.equal(await form.getByLabel("Orientation", { exact: true }).inputValue(), "inherit");
    await form.getByLabel("Orientation", { exact: true }).selectOption("landscape");
    await form.getByRole("button", { name: "Apply break settings", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    const landscape = await save(page);
    assertSaved("authored-break-orientation", documentBytes(heading, "", body.replace(
        "[.keep]\n<<<", "[.keep]\n[page-layout=landscape]\n<<<",
    ), "crlf"), landscape);
    await open(page, "page-break-orientation-reopened", landscape, heading);
    await openOrientation();
    assert.equal(await form.getByLabel("Orientation", { exact: true }).inputValue(), "landscape");
    await form.getByLabel("Orientation", { exact: true }).selectOption("inherit");
    await form.getByRole("button", { name: "Apply break settings", exact: true }).click();
    assertSaved("reset-page-break-orientation", original, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-page-break-orientation", landscape, await save(page));
}

async function publishedPdf(page) {
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", { timeout: 90000 }),
        page.getByRole("button", { name: "PDF preview", exact: true }).click(),
    ]);
    assert(response.ok(), `PDF preview returned HTTP ${response.status()}`);
    const pdf = await response.body();
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    return pdf;
}

async function auditBlankPageBreak(page) {
    const heading = "Equipment notes";
    const attributes = ":!pagenums:\n";
    const body = 'Before the blank sheet.\n\n<<<\n\n[.separator,custom="old,value"]\n<<<\n\nFinish the work.\n';
    const original = documentBytes(heading, attributes, body, "crlf");
    const expected = documentBytes(heading, attributes, body.replace(
        'custom="old,value"]\n<<<', 'custom="old,value"]\n[%always]\n<<<',
    ), "crlf");
    const canvas = preview(page);
    const form = page.getByRole("form", { name: "Page break properties", exact: true });
    const force = form.getByLabel("Always start a new page in PDF", { exact: true });
    const openBreak = async () => {
        await canvas.locator('[data-edit-break="page"]').nth(1).click();
        await page.getByRole("button", { name: "Page break properties", exact: true }).click();
    };
    const finishPage = async () => (await publishedPages(page)).findIndex(content => content.includes("Finish the work."));

    await open(page, "blank-page-break", original, heading);
    const originalPage = await finishPage();
    assert.ok(originalPage > 0);
    await openBreak();
    assert.equal(await force.isChecked(), false);
    await force.check();
    await force.press("Escape");
    await form.waitFor({ state: "hidden" });
    assertSaved("cancel the blank page option", original, await save(page));
    await openBreak();
    await force.check();
    await form.getByRole("button", { name: "Apply break settings", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assertSaved("save the forced break without changing the existing metadata", expected, await save(page));
    assert.equal(await finishPage(), originalPage + 1);
    await open(page, "reopen-blank-page-break", expected, heading);
    await openBreak();
    assert.equal(await force.isChecked(), true);
    await force.uncheck();
    await form.getByRole("button", { name: "Apply break settings", exact: true }).click();
    assertSaved("remove only the forced break option", original, await save(page));
    assert.equal(await finishPage(), originalPage);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("restore the blank page through Undo", expected, await save(page));
}

async function publishedPages(page) {
    return extractPdfText(await publishedPdf(page)).split("\f");
}

async function auditPublishingWarnings(page) {
    const heading = "Equipment notes";
    const missing = "missing-publishing-gauge.png";
    const before = "Before the missing figure.\n\n";
    const after = "Keep this material.\n";
    const original = documentBytes(heading, "", `${before}image::${missing}[Missing gauge]\n\n${after}`, "crlf");
    const repaired = documentBytes(heading, "", before + after, "crlf");
    const canvas = preview(page);
    const button = page.getByText("Publishing warnings", { exact: true });
    const render = async () => {
        const [response] = await Promise.all([
            page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
                && response.request().method() === "POST", { timeout: 90000 }),
            page.getByRole("button", { name: "PDF preview", exact: true }).click(),
        ]);
        assert(response.ok());
        await page.locator('iframe[title="Rendered PDF"]').waitFor();
        return extractPdfText(await response.body());
    };

    await open(page, "publish-with-a-missing-image", original, heading);
    assert.match(await render(), /Keep this material\./);
    await button.click();
    assert.match(await page.getByLabel("Publishing messages", { exact: true }).textContent(), /WARNING:.*missing-publishing-gauge\.png/);
    await page.getByRole("button", {name: "Edit Missing gauge", exact: true}).click();
    const form = page.getByRole("form", {name: "Edit image", exact: true});
    assert.equal(await form.getByRole("textbox", {name: "Image URL or path", exact: true}).inputValue(), missing);
    assert.equal(await form.getByRole("textbox", {name: "Description", exact: true}).inputValue(), "Missing gauge");
    await form.locator('input[type="file"]').setInputFiles({name: "gauge.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64")});
    await form.getByText("gauge.png", {exact: true}).waitFor();
    await form.getByRole("button", {name: "Apply image changes", exact: true}).click();
    const replaced = Buffer.from(original.toString().replace(missing, `data:image/png;base64,${testPng}`));
    assertSaved("replace the image named in the publishing warning", replaced, await save(page));
    assert.match(await render(), /Keep this material\./);
    assert.equal(await button.count(), 0);
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("restore the original missing figure", original, await save(page));
    await canvas.locator(".imageblock").click();
    await page.getByText("Organize block", { exact: true }).click();
    await page.getByRole("button", { name: "Delete image", exact: true }).click();
    assertSaved("fix the publishing warning through the editor", repaired, await save(page));
    assert.match(await render(), /Keep this material\./);
    assert.equal(await button.count(), 0);
    await page.getByRole("button", { name: "Back to editor", exact: true }).click();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the visual fix", original, await save(page));
    await render();
    await button.waitFor();
}

async function auditInlineImageWarning(page) {
    const heading = "Equipment symbols";
    const missing = "missing-inline-dial.png";
    const body = `Read the *gauge* and image:${missing}[Small dial,40,20,role=quiet] before continuing.  \n\nKeep this paragraph.\n`;
    const original = documentBytes(heading, "", body, "crlf");
    const replacement = `data:image/png;base64,${testPng}`;
    const revised = documentBytes(heading, "", body.replace(missing, replacement), "crlf");
    const warnings = page.getByText("Publishing warnings", {exact: true});

    await open(page, "inline-image-missing-in-pdf", original, heading);
    await page.getByRole("button", {name: "PDF preview", exact: true}).click();
    await warnings.click({timeout: 90000});
    assert.match(await page.getByLabel("Publishing messages", {exact: true}).textContent(), /missing-inline-dial\.png/);
    await page.getByRole("button", {name: "Edit Small dial", exact: true}).click();
    const form = page.getByRole("form", {name: "Edit inline element", exact: true});
    const target = form.getByLabel("Image path or URL", {exact: true});
    assert.equal(await target.inputValue(), missing);
    assert.equal(await form.getByLabel("Description (optional)", {exact: true}).inputValue(), "Small dial");
    await target.press("Escape");
    await form.waitFor({state: "hidden"});
    assertSaved("cancel the inline repair", original, await save(page));

    await page.getByRole("button", {name: "PDF preview", exact: true}).click();
    await warnings.click({timeout: 90000});
    await page.getByRole("button", {name: "Edit Small dial", exact: true}).click();
    await form.getByLabel("Upload inline image", {exact: true}).setInputFiles({
        name: "dial.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64"),
    });
    await form.getByText("dial.png", {exact: true}).waitFor();
    await form.getByRole("button", {name: "Apply inline changes", exact: true}).click();
    await form.waitFor({state: "hidden"});
    assertSaved("replace only the inline image, keeping its attributes and the surrounding words", revised, await save(page));
    const [response] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", {timeout: 90000}),
        page.getByRole("button", {name: "PDF preview", exact: true}).click(),
    ]);
    assert(response.ok());
    assert.match(extractPdfText(await response.body()), /Keep this paragraph\./);
    await page.locator('iframe[title="Rendered PDF"]').waitFor();
    assert.equal(await warnings.count(), 0);
    await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the inline repair", original, await save(page));
    await open(page, "reopen-a-repaired-inline-image", revised, heading);
    await preview(page).getByRole("img", {name: "Small dial", exact: true}).waitFor();
    assertSaved("reopen the repaired inline image", revised, await save(page));
}

async function auditBackgroundWarning(page) {
    const heading = "Equipment stationery";
    const missing = "missing-stationery.png";
    const header = `:pdf-theme: default\n:page-background-image: image:${missing}[fit=none,pdfwidth=40pt,position=top left,keep=original]\n`;
    const body = "Keep these instructions.  \n";
    const original = documentBytes(heading, header, body, "crlf");
    const revised = documentBytes(heading, header.replace(missing, `data:image/png;base64,${testPng}`), body, "crlf");
    const warnings = page.getByText("Publishing warnings", {exact: true});

    await open(page, "missing-paper-artwork", original, heading);
    const edit = async () => {
        await page.getByRole("button", {name: "PDF preview", exact: true}).click();
        await warnings.click({timeout: 90000});
        assert.match(await page.getByLabel("Publishing messages", {exact: true}).textContent(), /missing-stationery\.png/);
        await page.getByRole("button", {name: "Edit page background", exact: true}).click();
    };
    await edit();
    const form = page.getByRole("form", {name: "PDF publishing layout", exact: true});
    const target = form.getByLabel("Page background", {exact: true});
    assert.equal(await target.inputValue(), missing);
    assert(await target.evaluate(input => input.ownerDocument.activeElement === input));
    await target.press("Escape");
    await form.waitFor({state: "hidden"});
    assertSaved("cancel the background repair", original, await save(page));

    await edit();
    await form.getByLabel("Upload page background", {exact: true}).setInputFiles({
        name: "stationery.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64"),
    });
    await form.getByText("Embedded image", {exact: true}).waitFor();
    await form.getByRole("button", {name: "Apply publishing layout", exact: true}).click();
    await form.waitFor({state: "hidden"});
    assertSaved("replace the missing page background and preserve its placement", revised, await save(page));
    const [repairedPdf] = await Promise.all([
        page.waitForResponse(response => new URL(response.url()).pathname === "/api/pdf-preview"
            && response.request().method() === "POST", {timeout: 90000}),
        page.getByRole("button", {name: "PDF preview", exact: true}).click(),
    ]);
    assert(repairedPdf.ok());
    assert.equal(repairedPdf.headers()["x-asciidoc-publishing-diagnostics"], undefined);
    assert.match(extractPdfText(await repairedPdf.body()), /Keep these instructions\./);
    await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the page background repair", original, await save(page));
    await edit();
    await target.press("Escape");
    await open(page, "reopen-repaired-paper-artwork", revised, heading);
    assertSaved("open a repaired page background", revised, await save(page));
}

async function auditBrokenCrossReference(page) {
    const heading = "Equipment procedures";
    const body = "Read <<retired,*the retired procedure*>> before proceeding. See <<printing,the print-only note>>.  \n\n"
        + "<<<\n\n[[inspection]]\n== Current inspection\n\nCheck the housing.\n\n"
        + "ifdef::backend-pdf[]\n[[printing]]\n.Print note\nVerify the printed inspection date.\nendif::[]\n";
    const original = documentBytes(heading, ":toc:\n", body, "crlf");
    const revised = documentBytes(heading, ":toc:\n", body.replace("<<retired,", "<<inspection,"), "crlf");
    const form = page.locator("form.link-panel");
    const review = page.getByText("Unresolved cross-references", {exact: true});
    const repair = async () => {
        await page.getByRole("button", {name: "PDF preview", exact: true}).click();
        await review.click({timeout: 90000});
        assert.equal(await page.getByRole("button", {name: "Edit the print-only note", exact: true}).count(), 0);
        await page.getByRole("button", {name: "Edit the retired procedure", exact: true}).click();
        await form.waitFor();
    };

    await open(page, "review-an-unresolved-reference", original, heading);
    await repair();
    assert.equal(await form.getByLabel("Link to", {exact: true}).inputValue(), "#retired");
    await form.getByLabel("Link to", {exact: true}).press("Escape");
    await form.waitFor({state: "hidden"});
    assertSaved("cancel the review edit", original, await save(page));

    await repair();
    await form.getByLabel("Destination in this document", {exact: true}).selectOption({label: "Current inspection"});
    await form.getByRole("button", {name: "Save link", exact: true}).click();
    await form.waitFor({state: "hidden"});
    assertSaved("preserve link markup and edit only its unresolved destination", revised, await save(page));
    const target = preview(page).getByRole("link", {name: "the retired procedure", exact: true});
    assert.equal(await target.getAttribute("href"), "#inspection");
    await target.locator("strong").waitFor();
    const pdf = await publishedPdf(page);
    if (process.env.PDF_GEOMETRY_PYTHON) {
        assert(pdfNamedLinks(pdf).some(([page, destination, end]) => page === 0 && destination === "inspection" && end === 1));
    }
    await page.getByRole("button", {name: "PDF preview", exact: true}).click();
    await page.locator('iframe[title="Rendered PDF"]').waitFor({timeout: 90000});
    assert.equal(await review.count(), 0);
    await page.getByRole("button", {name: "Back to editor", exact: true}).click();
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the repaired reference", original, await save(page));
    await open(page, "reopen-a-repaired-reference", revised, heading);
    assert.equal(await target.getAttribute("href"), "#inspection");
}

async function auditSwitchTemplateMetadata(page) {
    const title = "Valve reference";
    const subtitle = "Workshop edition";
    const heading = `${title}: ${subtitle}`;
    const body = "Keep this material through the template switch.";
    const authorList = "Mara Lind, Quinn Cole";
    const canvas = preview(page);
    const form = page.getByRole("form", { name: "Document settings", exact: true });
    const template = form.getByRole("combobox", { name: "Template", exact: true });
    const field = (label) => form.getByRole("textbox", { name: label, exact: true });
    const revision = () => form.getByText("Revision information", { exact: true }).click();
    const settings = () => chooseCommand(page, "document", "Document settings");
    const selectTemplate = async (label) => {
        await settings();
        await template.selectOption({ label });
        await form.getByRole("button", { name: "Apply settings", exact: true }).click();
        await form.waitFor({ state: "hidden" });
    };
    const checkPdf = async () => {
        const pdf = await publishedPdf(page);
        assert(extractPdfText(pdf).includes(body));
        const metadata = JSON.parse(execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
import io, json, sys
from pypdf import PdfReader
metadata = PdfReader(io.BytesIO(sys.stdin.buffer.read())).metadata
print(json.dumps([metadata.title, metadata.author]))
`], { input: pdf, encoding: "utf8", timeout: 30000 }));
        assert.deepEqual(metadata, [heading, authorList]);
    };
    const withoutTheme = (bytes) => bytes.toString().replace(/^:pdf-theme(?:sdir)?:[^\n]*\n/gm, "");

    await page.getByRole("button", { name: "New document", exact: true }).click();
    await template.selectOption({ label: "Book" });
    await field("Title").fill(title);
    await field("Subtitle").fill(subtitle);
    await field("Author").fill("Mara Lind");
    await field("Email or website").fill("mara@example.invalid");
    await form.getByRole("button", { name: "Add author", exact: true }).click();
    await field("Author 2").fill("Quinn Cole");
    await field("Email or website 2").fill("quinn@example.invalid");
    await revision();
    await field("Revision number").fill("2.3");
    await field("Revision date").fill("2026-04-04");
    await field("Revision note").fill("Approved for release");
    await form.getByRole("button", { name: "Create document", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    await page.keyboard.insertText(body);
    await canvas.getByText(body, { exact: true }).waitFor();
    const book = await save(page);
    assert.match(book.toString(), /^= Valve reference: Workshop edition\nMara Lind <mara@example\.invalid>; Quinn Cole <quinn@example\.invalid>\n:doctype: book\n:revnumber: 2\.3\n:revdate: 2026-04-04\n:revremark: Approved for release\n/m);

    await selectTemplate(process.env.PDF_TABLE_TEMPLATE);
    const first = await save(page);
    assert.equal(withoutTheme(first), book.toString());
    await checkPdf();

    await selectTemplate(process.env.PDF_SECOND_TEMPLATE);
    const second = await save(page);
    assert.equal(withoutTheme(second), book.toString());
    assert(publishedThemeChanged(first, second));
    await checkPdf();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the complete template switch", first, await save(page));
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    assertSaved("redo the complete template switch", second, await save(page));

    await open(page, "reopen-all-metadata-after-template-switch", second, heading);
    await settings();
    assert.equal(await template.locator("option:checked").textContent(), process.env.PDF_SECOND_TEMPLATE);
    assert.equal(await field("Subtitle").inputValue(), subtitle);
    assert.equal(await field("Author 2").inputValue(), "Quinn Cole");
    await revision();
    assert.equal(await field("Revision note").inputValue(), "Approved for release");
    await form.getByRole("button", { name: "Cancel", exact: true }).click();
    assertSaved("all authored metadata and content survive reopening", second, await save(page));
}

async function auditColumnBreak(page) {
    const heading = "Equipment columns";
    const body = 'Left column note.\n\n[.keep,custom="old,value"]\n<<<\n\nRight column note.\n';
    const original = documentBytes(heading, "", body, "crlf");
    const revised = documentBytes(heading, "", body.replace(
        'custom="old,value"]\n<<<', 'custom="old,value"]\n[.column]\n<<<',
    ), "crlf");
    const canvas = preview(page);
    const form = page.getByRole("form", { name: "Page break properties", exact: true });
    const scope = form.getByRole("combobox", { name: "Advance to", exact: true });
    const openBreak = async () => {
        await canvas.locator('[data-edit-break="page"]').click();
        await page.getByRole("button", { name: "Page break properties", exact: true }).click();
    };

    await open(page, "edit-column-break", original, heading);
    const before = await publishedPages(page);
    assert.match(before[0], /Left column note\./);
    assert.match(before[1], /Right column note\./);
    await openBreak();
    assert.equal(await scope.inputValue(), "page");
    await scope.selectOption("column");
    await form.getByRole("button", { name: "Apply break settings", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assertSaved("write the column-break role without changing other metadata", revised, await save(page));
    const after = await publishedPages(page);
    assert.match(after[0], /Left column note\.\s{4,}Right column note\./);
    assert.deepEqual(after.slice(1).map(text => text.trim()).filter(Boolean), []);
    await open(page, "reopen-column-break", revised, heading);
    await openBreak();
    assert.equal(await scope.inputValue(), "column");
    await scope.selectOption("page");
    await scope.press("Escape");
    assertSaved("cancel the return to a page break", revised, await save(page));
    await openBreak();
    await scope.selectOption("page");
    await form.getByRole("button", { name: "Apply break settings", exact: true }).click();
    assertSaved("clear the column-break role", original, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the return to a page break", revised, await save(page));
}

async function auditBlankPublishingJourney(page) {
    const heading = "Gauge maintenance guide";
    const template = process.env.PDF_TABLE_TEMPLATE;
    const canvas = preview(page);
    await page.getByRole("button", { name: "New document", exact: true }).click();
    const settings = page.getByRole("form", { name: "Document settings", exact: true });
    await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: template });
    await settings.getByLabel("Title", { exact: true }).fill(heading);
    await settings.getByLabel("Author", { exact: true }).fill("Alex Writer");
    await settings.getByText("Show table of contents", { exact: true }).click();
    await settings.getByRole("button", { name: "Create document", exact: true }).click();
    await canvas.getByRole("heading", { level: 1, name: heading, exact: true }).waitFor();
    assert.equal(await page.locator("textarea.source").isVisible(), false);
    await page.keyboard.insertText("Refer to the checklist.");
    const introduction = canvas.getByText("Refer to the checklist.", { exact: true });
    await introduction.waitFor();
    const linkForm = page.locator("form.link-panel");

    await chooseCommand(page, "insert", { title: "Insert a page break after the current block" });
    await chooseCommand(page, "insert", "Add section");
    await linkForm.getByLabel("Text", { exact: true }).fill("Inspection steps");
    await linkForm.getByRole("button", { name: "Add section", exact: true }).click();
    const section = canvas.getByRole("heading", { name: "Inspection steps", exact: true });
    const sectionId = await section.getAttribute("id");
    assert.ok(sectionId, "the section has a generated destination");
    const destination = `#${sectionId}`;
    assert(await selectText(introduction, "checklist", true));
    await page.getByTitle("Insert a link", { exact: true }).click();
    await linkForm.getByLabel("Destination in this document", {exact: true}).selectOption({label: "Inspection steps"});
    await linkForm.getByRole("button", { name: "Insert link", exact: true }).click();
    const checklist = canvas.locator(".paragraph").getByRole("link", {name: "checklist", exact: true});
    assert.equal(await checklist.getAttribute("href"), destination);
    await checklist.hover();
    await canvas.getByRole("button", {name: "Edit link", exact: true}).click();
    assert.equal(await linkForm.getByLabel("Link to", {exact: true}).inputValue(), destination);
    await linkForm.getByLabel("Text", {exact: true}).fill("inspection checklist");
    await linkForm.getByRole("button", {name: "Save link", exact: true}).click();
    assert.equal(await canvas.locator(".paragraph").getByRole("link", {name: "inspection checklist", exact: true}).getAttribute("href"), destination);

    await section.press("End");
    await page.keyboard.press("Enter");
    await page.keyboard.insertText("Check the housing");
    await canvas.locator('p[contenteditable="true"]').getByText("Check the housing", { exact: true }).waitFor();
    await page.getByTitle("Bulleted list", { exact: true }).click();
    const firstItem = canvas.locator(".ulist li p").getByText("Check the housing", { exact: true });
    await firstItem.waitFor();
    assert.equal(await firstItem.evaluate(item => {
        const document = item.ownerDocument;
        const selection = document.getSelection();
        if (item.closest('[contenteditable="true"]') !== document.activeElement
            || !item.contains(selection?.focusNode)) return false;
        const prefix = document.createRange();
        prefix.selectNodeContents(item);
        prefix.setEnd(selection.focusNode, selection.focusOffset);
        return prefix.toString() === item.textContent;
    }), true, "converting to bullets preserves the caret at the end of the new item");
    await page.keyboard.press("Enter");
    await page.keyboard.insertText("Record the pressure");
    await canvas.locator(".ulist").getByText("Record the pressure", { exact: true }).waitFor();
    assert.deepEqual(await canvas.locator(".ulist li p").allTextContents(), ["Check the housing", "Record the pressure"]);
    const beforeInsertion = await save(page);
    await firstItem.evaluate(item => item.scrollIntoView({block: "center", behavior: "instant"}));
    await firstItem.click({timeout: 12000});
    assert(await firstItem.evaluate(item => {
        const doc = item.ownerDocument;
        return doc.activeElement === item.closest('[contenteditable="true"]')
            && item.contains(doc.getSelection()?.focusNode);
    }), "clicking the first bullet must place the caret in that item");
    await page.getByRole("button", {name: "Insert item after", exact: true}).click();
    await page.keyboard.insertText("Read the gauge");
    assertSaved("insert a bullet between the two just created", Buffer.from(beforeInsertion.toString().replace(
        "* Check the housing\n* Record the pressure", "* Check the housing\n* Read the gauge\n* Record the pressure")), await save(page));
    assert.deepEqual(await canvas.locator(".ulist li p").allTextContents(), ["Check the housing", "Read the gauge", "Record the pressure"]);

    await page.getByTitle("Insert an image", { exact: true }).click();
    const imageForm = page.getByRole("form", { name: "Insert image", exact: true });
    await imageForm.locator('input[type="file"]').setInputFiles({
        name: "pressure-gauge.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64"),
    });
    await imageForm.getByText("pressure-gauge.png", { exact: true }).waitFor();
    await imageForm.getByLabel("Description", { exact: true }).fill("Pressure gauge");
    await imageForm.getByRole("button", { name: "Insert image", exact: true }).click();
    const image = canvas.getByRole("img", { name: "Pressure gauge", exact: true });
    await image.waitFor();
    await image.click();
    await chooseCommand(page, "insert", "Insert block…");
    const insert = page.getByRole("form", { name: "Insert block", exact: true });
    await insert.getByLabel("Block type", { exact: true }).selectOption({label: "Table"});
    await insert.getByLabel("Table data", { exact: true }).selectOption("csv");
    await insert.getByLabel("Paste table data", { exact: true }).fill("Part,Result\nGauge,Ready");
    await insert.getByRole("button", { name: "Insert", exact: true }).click();
    await canvas.getByRole("cell", { name: "Ready", exact: true }).waitFor();

    const pages = await publishedPages(page);
    const introPage = pages.findIndex(text => /Refer to the inspection checklist/.test(text));
    assert(introPage >= 0);
    assert.match(pages.slice(introPage + 1).join("\n"), /Check the housing[\s\S]*Read the gauge[\s\S]*Record the pressure/);
    assert(pages.some(text => /Gauge\s+Ready/.test(text)));
    const saved = await save(page);
    await open(page, "reopen-inspection-guide", saved, heading);
    const tocEntry = canvas.locator("#toc").getByRole("link", { name: "Inspection steps", exact: true });
    assert.equal(await tocEntry.getAttribute("href"), destination);
    await image.waitFor();
    await canvas.getByRole("cell", { name: "Ready", exact: true }).waitFor();
    assertSaved("the complete visual draft is stable after reopen", saved, await save(page));
    assert.deepEqual(await publishedPages(page), pages);
    const secondTemplate = process.env.PDF_SECOND_TEMPLATE;
    if (secondTemplate) {
        await chooseCommand(page, "document", "Document settings");
        await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: secondTemplate });
        await settings.getByText("Contents, numbering, and page layout", { exact: true }).click();
        await settings.getByLabel("PDF paper size", { exact: true }).fill("A4");
        await settings.getByRole("combobox", { name: "PDF orientation", exact: true }).selectOption("landscape");
        await settings.getByRole("button", { name: "Apply settings", exact: true }).click();
        const switched = await save(page);
        const body = (bytes) => bytes.toString().slice(bytes.toString().indexOf("\n\n"));
        assert.equal(body(switched), body(saved));
        assert.match(switched.toString(), /^:pdf-page-layout: landscape$/m);
        assert(publishedThemeChanged(saved, switched));
        await open(page, "reopen-inspection-guide-in-second-template", switched, heading);
        await canvas.getByRole("cell", { name: "Ready", exact: true }).waitFor();
        assert.equal(await tocEntry.getAttribute("href"), destination);
        const secondPages = await publishedPages(page);
        assert(secondPages.some(text => /Gauge\s+Ready/.test(text)));
        assert.notDeepEqual(secondPages, pages);

        await chooseCommand(page, "insert", "Add section");
        await linkForm.getByLabel("Text", { exact: true }).fill("Review notes");
        await linkForm.getByRole("button", { name: "Add section", exact: true }).click();
        const review = canvas.getByRole("heading", { name: "Review notes", exact: true });
        await review.press("Enter");
        await page.keyboard.insertText("Keep the inspection record.");
        const withReview = await save(page);
        await review.click();
        await page.getByRole("button", { name: "Move section up", exact: true }).click();
        const reordered = await save(page);
        assert(reordered.toString().indexOf("== Review notes") < reordered.toString().indexOf("== Inspection steps"));
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo the complete section move in the themed draft", withReview, await save(page));
        await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
        assertSaved("redo the complete section move in the themed draft", reordered, await save(page));

        await review.hover();
        page.once("dialog", dialog => dialog.accept());
        await canvas.getByRole("button", { name: "Delete section", exact: true }).click();
        await review.waitFor({state: "hidden"});
        await canvas.getByRole("cell", { name: "Ready", exact: true }).waitFor();
        await image.waitFor();
        assert.equal(await tocEntry.getAttribute("href"), destination);
        await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
        assertSaved("undo section deletion in the themed draft", reordered, await save(page));
    }
}

function publishedThemeChanged(before, after) {
    const theme = (bytes) => bytes.toString().match(/^:pdf-theme: (\S.*)$/m)?.[1];
    return !!theme(after) && theme(before) !== theme(after);
}

async function auditMovePublishedPageBreak(page) {
    const heading = "Publishing page breaks";
    const attributes = ":pdf-page-size: A6\n";
    const original = documentBytes(heading, attributes,
        "Check before the break.\n\n<<<\n\nInspect the gauge.\n\nRecord the pressure.\n");
    const target = () => preview(page).locator('div[style="page-break-after: always;"]');
    await open(page, "move-page-break-in-published-output", original, heading);
    let pages = await publishedPages(page);
    assert.match(pages[0], /Check before the break/);
    assert.match(pages[1], /Inspect the gauge/);
    await target().click();
    await page.getByText("Organize block", { exact: true }).click();
    await page.getByRole("button", { name: "Move block down", exact: true }).click();
    const changed = await save(page);
    const expected = documentBytes(heading, attributes,
        "Check before the break.\n\nInspect the gauge.\n\n<<<\n\nRecord the pressure.\n");
    assertSaved("page break moved after gauge inspection", expected, changed);
    pages = await publishedPages(page);
    assert.match(pages[0], /Inspect the gauge/);
    assert.match(pages[1], /Record the pressure/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo published page break movement", original, await save(page));
    await open(page, "moved-page-break-reopened", changed, heading);
    await target().waitFor();
    pages = await publishedPages(page);
    assert.match(pages[0], /Inspect the gauge/);
    assert.match(pages[1], /Record the pressure/);
}

async function auditKeepTogether(page) {
    const heading = "Test block pagination";
    const attributes = ":pdf-page-size: A6\n";
    const preceding = Array.from({length: 7}, (_, index) => `Preparation instruction ${index}.`).join("\n\n");
    const body = `${preceding}\n\n.Example procedure\n====\nStart inspecting.\n\nCheck the pressure and the seal.\n\nVerify each connection.\n\nFinish inspecting.\n====\n`;
    const original = documentBytes(heading, attributes, body);
    await open(page, "block-pagination", original, heading);
    let pages = await publishedPages(page);
    assert.match(pages[0], /Start inspecting/);
    assert.match(pages[1], /Finish inspecting/);
    await preview(page).getByText("Start inspecting.", { exact: true }).click();
    await page.getByRole("button", { name: "Container properties", exact: true }).click();
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    await form.getByLabel("Keep together in PDF", { exact: true }).check();
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    await form.waitFor({state:"hidden"});
    pages = await publishedPages(page);
    assert.doesNotMatch(pages[0], /Example procedure|Start inspecting/);
    assert.match(pages[1], /Example procedure[\s\S]*Start inspecting[\s\S]*Finish inspecting/);
    const packed = await save(page);
    assert.match(packed.toString(), /\.Example procedure\n\[.*unbreakable.*\]\n====/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo keep together", original, await save(page));
    await open(page, "block-pagination-reopened", packed, heading);
    await preview(page).getByText("Start inspecting.", { exact: true }).click();
    await page.getByRole("button", { name: "Container properties", exact: true }).click();
    assert(await form.getByLabel("Keep together in PDF", { exact: true }).isChecked());
}

async function auditAutomaticReflow(page) {
    const heading = "Automatic page reflow";
    const original = documentBytes(heading, ":pdf-page-size: A6\n", "Beginning of inspection.\n\nFinal pressure reading.\n");
    await open(page, "automatic-reflow", original, heading);
    const before = await publishedPages(page);
    assert.match(before[0], /Beginning of inspection[\s\S]*Final pressure reading/);
    const first = preview(page).getByText("Beginning of inspection.", { exact: true });
    assert(await selectText(first, "inspection.", false));
    const added = Array.from({length: 24}, (_, index) => `Additional inspection step ${index + 1}.`).join("\n\n");
    await dispatchPaste(first, "", added);
    await preview(page).getByText("Additional inspection step 24.", { exact: true }).waitFor();
    const expanded = await save(page);
    assert(!expanded.toString().includes("<<<"));
    const after = await publishedPages(page);
    assert.match(after[0], /Beginning of inspection/);
    assert(after.findIndex(text => /Final pressure reading/.test(text)) > 0);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the edit that caused reflow", original, await save(page));
    assert.deepEqual(await publishedPages(page), before);
    await open(page, "automatic-reflow-reopened", expanded, heading);
    assert.deepEqual(await publishedPages(page), after);
}

async function auditOutline(page) {
    const heading = "Outline";
    const original = documentBytes(heading, "", "== Setup\n\nRead this.\n\n=== Connect\n\nFollow this.\n\n== Verify\n\nInspect the result.\n");
    await open(page, "outline", original, heading);
    const frame = preview(page);
    assert.equal(await frame.locator("#toc").count(), 0);
    const outline = page.getByRole("navigation", { name: "Document outline", exact: true });
    await outline.getByRole("button", { name: "Connect", exact: true }).click();
    await outline.locator("[aria-current=true]").getByText("Connect", { exact: true }).waitFor();
    const connected = frame.getByRole("heading", { name: "Connect", exact: true });
    assert(await connected.evaluate((heading) => heading === heading.ownerDocument.activeElement));
    assertSaved("navigate-outline", original, await save(page));
}

async function auditDiscreteHeading(page) {
    const heading = "Heading styles";
    const original = documentBytes(heading, ":toc:\n", "[[side-note]]\n== Side note\n\n== Procedure\n\nKeep this procedure.\n");
    const frame = preview(page);
    await open(page, "heading-styles", original, heading);
    await frame.getByRole("heading", { name: "Side note", exact: true }).click();
    await page.getByRole("button", { name: "Section properties", exact: true }).click();
    const form = page.getByRole("form", { name: "Section properties", exact: true });
    await form.getByLabel("Section style", { exact: true }).selectOption({ label: "Discrete heading" });
    await form.getByRole("button", { name: "Apply section style", exact: true }).click();
    const discrete = frame.locator("h2.discrete#side-note");
    await discrete.getByText("Side note", { exact: true }).waitFor();
    assert.equal(await frame.locator("#toc").getByRole("link", { name: "Side note", exact: true }).count(), 0);
    assert(await selectText(discrete, "Side note", true));
    await page.keyboard.insertText("Safety note");
    const edited = await save(page);
    assert.match(edited.toString(), /\[\[side-note\]\]\n\[discrete\]\n== Safety note\n\n== Procedure/);
    await open(page, "discrete-heading-reopened", edited, heading);
    await frame.locator("h2.discrete#side-note").getByText("Safety note", { exact: true }).waitFor();
}

async function auditBookPart(page) {
    const heading = "Workshop book";
    const frame = preview(page);
    await page.getByRole("button", { name: "New document", exact: true }).click();
    const settings = page.getByRole("form", { name: "Document settings", exact: true });
    await settings.getByRole("combobox", { name: "Template", exact: true }).selectOption({ label: "Book" });
    await settings.getByLabel("Title", { exact: true }).fill(heading);
    await settings.getByRole("button", { name: "Create document", exact: true }).click();
    await frame.getByRole("heading", { name: heading, exact: true }).waitFor();
    await chooseCommand(page, "insert", "Add section");
    const form = page.locator("form.link-panel");
    await form.getByLabel("Section style", { exact: true }).selectOption({ label: "Book part" });
    await form.getByLabel("Text", { exact: true }).fill("Installation");
    await form.getByLabel("First chapter", { exact: true }).fill("Unpack the assembly");
    await form.getByRole("button", { name: "Add section", exact: true }).click();
    await frame.locator("h1.sect0").getByText("Installation", { exact: true }).waitFor();
    await frame.getByRole("heading", { name: "Unpack the assembly", exact: true }).waitFor();
    const saved = await save(page);
    assert.match(saved.toString(), /:doctype: book[\s\S]*\n= Installation\n\n== Unpack the assembly/);
    await open(page, "book-part-reopened", saved, heading);
    await frame.locator("h1.sect0").getByText("Installation", { exact: true }).waitFor();
}

async function auditBookNumbering(page) {
    const heading = "Equipment handbook";
    const header = ":doctype: book\n:pdf-theme: default\n";
    const body = "[dedication]\n= Safety dedication\n\nDedicated to inspectors.\n\n= Inspection\n\n== Check the machine\n\nRetain the notes.\n\n[appendix]\n= Forms\n\nUse this form.\n";
    const original = documentBytes(heading, header, body, "crlf");
    await open(page, "book-section-numbering", original, heading);
    const form = page.getByRole("form", { name: "Document settings", exact: true });
    const openLayout = async () => {
        await chooseCommand(page, "document", "Document settings");
        await form.getByText("Contents, numbering, and page layout", { exact: true }).click();
    };
    const apply = async () => {
        await form.getByRole("button", { name: "Apply settings", exact: true }).click();
        await form.waitFor({ state: "hidden" });
    };
    const numberSections = form.getByLabel("Number sections", { exact: true });
    const numberSpecial = form.getByLabel("Include special sections in numbering", { exact: true });
    const numberParts = form.getByLabel("Number book parts", { exact: true });
    const appendix = form.getByLabel("Appendix label", { exact: true });
    const part = form.getByLabel("Book part label", { exact: true });
    const chapter = form.getByLabel("Chapter label", { exact: true });
    await openLayout();
    await numberSections.check();
    await numberSpecial.check();
    await numberParts.check();
    await appendix.fill("Supplement");
    await part.fill("Division");
    await chapter.fill("Procedure");
    await apply();
    const numbered = header + ":appendix-caption: Supplement\n:chapter-signifier: Procedure\n:part-signifier: Division\n:partnums:\n:sectnums: all\n";
    const expected = documentBytes(heading, numbered, body, "crlf");
    const authored = await save(page);
    assertSaved("book-numbering-and-labels", expected, authored);
    const published = (await publishedPages(page)).join("\n");
    for (const text of ["Division I: Inspection", "Procedure 1. Safety dedication", "Procedure 2. Check the machine", "Supplement A: Forms"]) {
        assert(published.includes(text), `Missing ${text} from ${JSON.stringify(published)}`);
    }
    await open(page, "book-section-numbering-reopened", authored, heading);
    await openLayout();
    assert.equal(await numberSpecial.isChecked(), true);
    assert.equal(await numberParts.isChecked(), true);
    assert.equal(await part.inputValue(), "Division");
    await numberSpecial.uncheck();
    await apply();
    assertSaved("book-numbering-excludes-special-sections", documentBytes(heading, numbered.replace(":sectnums: all", ":sectnums: "), body, "crlf"), await save(page));
    const regular = (await publishedPages(page)).join("\n");
    assert(!regular.includes("Procedure 1. Safety dedication"));
    assert(regular.includes("Procedure 1. Check the machine"));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-book-numbering-change", expected, await save(page));
}

async function auditDocumentLayout(page) {
    const heading = "Publication layout";
    await open(page, "document-layout", documentBytes(heading, "", "== First section\n\nText.\n"), heading);
    await chooseCommand(page, "document", "Document settings");
    const panel = page.getByRole("form", { name: "Document settings" });
    await panel.getByLabel("Show table of contents", { exact: true }).check();
    await panel.getByText("Contents, numbering, and page layout", { exact: true }).click();
    await panel.getByLabel("Contents title", { exact: true }).fill("Topics");
    await panel.getByLabel("Contents depth", { exact: true }).fill("3");
    await panel.getByLabel("Number sections", { exact: true }).check();
    await panel.getByLabel("PDF paper size", { exact: true }).fill("A4");
    await panel.getByLabel("PDF orientation", { exact: true }).selectOption("landscape");
    await panel.getByRole("button", { name: "Apply settings", exact: true }).click();
    await preview(page).locator("#toctitle").getByText("Topics", { exact: true }).waitFor();
    const saved = (await save(page)).toString();
    for (const attribute of [":toc-title: Topics", ":toclevels: 3", ":sectnums:", ":pdf-page-size: A4", ":pdf-page-layout: landscape"]) {
        assert(saved.split("\n").includes(attribute), `missing ${attribute}`);
    }
}

async function auditPublishingLayout(page) {
    const heading = "Publishing layout";
    const original = documentBytes(heading, ":toc: auto\n", "== Safety\n\nRetain this text.\n\n<<<\n\nAnother page.\n", "crlf");
    const openLayout = () => chooseCommand(page, "document", "PDF publishing layout…");
    const form = page.getByRole("form", { name: "PDF publishing layout", exact: true });
    await open(page, "publishing-layout", original, heading);
    await openLayout();
    await form.getByLabel("Title page", { exact: true }).selectOption("dedicated");
    await form.getByLabel("Front cover", { exact: true }).selectOption("blank");
    await form.getByLabel("Back cover", { exact: true }).selectOption("omit");
    await form.getByLabel("Page margins", { exact: true }).fill("1in 0.75in");
    await form.getByLabel("Show page numbers", { exact: true }).uncheck();
    await form.getByRole("button", { name: "Apply publishing layout", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    const changed = await save(page);
    for (const attr of [":title-page:", ":!pagenums:", ":front-cover-image:", ":back-cover-image: none", ":pdf-page-margin: [1in, 0.75in]"]) {
        assert(changed.toString().split("\r\n").includes(attr), `Missing publishing setting ${attr}`);
    }
    assert(changed.toString().endsWith("\r\n\r\n== Safety\r\n\r\nRetain this text.\r\n\r\n<<<\r\n\r\nAnother page.\r\n"));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-publishing-layout", original, await save(page));
    await open(page, "publishing-layout-reopened", changed, heading);
    await openLayout();
    assert.equal(await form.getByLabel("Page margins", { exact: true }).inputValue(), "1in 0.75in");
    assert.equal(await form.getByLabel("Show page numbers", { exact: true }).isChecked(), false);
    await form.getByLabel("Back cover", { exact: true }).selectOption("blank");
    await form.getByLabel("Back cover", { exact: true }).press("Escape");
    await form.waitFor({ state: "hidden" });
    assertSaved("cancel-publishing-layout", changed, await save(page));
}

async function auditTableProperties(page) {
    const heading = "Table formatting";
    const original = "[cols=\"1,1\",stripes=none]\n|===\n| Part | Quantity\n\n| Bolt | 3\n| Washer | 6\n|===\n";
    await open(page, "table-properties", documentBytes(heading, "", original), heading);
    const frame = preview(page);
    const table = frame.locator("table.tableblock");
    await table.getByText("Bolt", { exact: true }).hover();
    await frame.getByRole("button", { name: "Edit table", exact: true }).click();
    const form = page.getByRole("form", { name: "Table properties", exact: true });
    await form.getByLabel("Caption", { exact: true }).fill("Inventory");
    await form.getByLabel("Header row", { exact: true }).check();
    await form.getByLabel("Footer row", { exact: true }).check();
    await form.getByLabel("Row shading", { exact: true }).selectOption("even");
    await form.getByText("Table layout", { exact: true }).click();
    await form.getByLabel("Frame", { exact: true }).selectOption("ends");
    await form.getByLabel("Grid", { exact: true }).selectOption("rows");
    await form.getByLabel("Table alignment", { exact: true }).selectOption("center");
    await form.getByLabel("Table width (%)", { exact: true }).fill("70");
    await form.getByText("Column layout", { exact: true }).click();
    await form.getByLabel("Column 1 width", { exact: true }).fill("2");
    await form.getByLabel("Column 2 Horizontal alignment", { exact: true }).selectOption("right");
    await form.getByRole("button", { name: "Apply table properties", exact: true }).click();
    await table.locator("thead").getByText("Part", { exact: true }).waitFor();
    await table.locator("tfoot").getByText("Washer", { exact: true }).waitFor();
    const saved = (await save(page)).toString();
    assert.match(saved, /\.Inventory\n/);
    assert.match(saved, /cols="2,[^"]*1[^"]*"/);
    assert.match(saved, /stripes=even/);
    assert.match(saved, /frame="?ends/);
    assert.match(saved, /grid="?rows/);
    assert.match(saved, /width="?70/);
    await table.locator("tbody td.halign-right").getByText("3", { exact: true }).waitFor();
    assert(saved.includes("| Bolt | 3\n| Washer | 6\n"), "table cell bytes changed");
}

async function auditListStructure(page) {
    const heading = "List organization";
    const old = documentBytes(heading, "", "* First item\n* Parent item\n** Retain this child\n* Last item\n\nAn independent paragraph.\n");
    await open(page, "list-organization", old, heading);
    const frame = preview(page);
    await frame.getByText("Parent item", { exact: true }).click();
    await page.getByRole("button", { name: "Move item up", exact: true }).click();
    const moved = await save(page);
    assert.match(moved.toString(), /\* Parent item\n\*\* Retain this child\n\* First item\n\* Last item/);
    const before = await canvasSnapshot(frame.locator("#content"));
    await frame.getByText("First item", { exact: true }).hover();
    const trash = frame.getByRole("button", { name: "Delete list item", exact: true });
    await trash.hover();
    assert.deepEqual(await canvasSnapshot(frame.locator("#content")), before);
    await trash.click();
    const removed = (await save(page)).toString();
    assert.match(removed, /\* Parent item\n\*\* Retain this child\n\* Last item\n\nAn independent paragraph/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-list-deletion", moved, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-list-reorder", old, await save(page));

    await frame.getByText("First item", { exact: true }).click();
    await page.keyboard.press("Alt+Shift+Enter");
    const keyboardDeleted = await save(page);
    assert(!keyboardDeleted.toString().includes("* First item"));
    assert(keyboardDeleted.toString().includes("** Retain this child"));

    const sidebar = "* Parent\n+\n****\n* Sidebar child\n* Keep sidebar item\n****\n** Direct child\n* Later\n";
    await open(page, "list-in-sidebar", documentBytes(heading, "", sidebar), heading);
    await frame.getByText("Sidebar child", { exact: true }).hover();
    await trash.click();
    assertSaved("delete-sidebar-item", documentBytes(heading, "", sidebar.replace("* Sidebar child\n", "")), await save(page));

    const numbered = "Before.\n\n[start=3]\n3. First list target\n4. First list keep\n\n[start=3]\n3. Second list target\n4. Second list keep\n";
    await open(page, "list-position-after-edit", documentBytes(heading, "", numbered), heading);
    assert(await selectText(frame.getByText("Before.", { exact: true }), "Before.", false));
    for (const word of ["One", "Two", "Three", "Four"]) {
        await page.keyboard.press("Shift+Enter");
        await page.keyboard.insertText(word);
    }
    await frame.getByText("Second list target", { exact: true }).hover();
    await trash.click();
    const afterTyping = (await save(page)).toString();
    assert(afterTyping.includes("3. First list target\n4. First list keep"), afterTyping);
    assert(afterTyping.includes("3. Second list keep"), afterTyping);
    assert(!afterTyping.includes("Second list target"), afterTyping);
}

async function auditInlineElements(page) {
    const heading = "Semantic text";
    await open(page, "inline-elements", documentBytes(heading, "", "Press Save to finish.\n"), heading);
    const frame = preview(page);
    const paragraph = frame.locator(".paragraph p").first();
    assert(await selectText(paragraph, "Save", true));
    await chooseCommand(page, "insert", "Insert inline element…");
    const form = page.getByRole("form", { name: "Insert inline element", exact: true });
    await form.getByLabel("Element type", { exact: true }).selectOption({ label: "Keyboard shortcut" });
    await form.getByLabel("Keys (for example Ctrl+S)", { exact: true }).fill("Ctrl+S");
    await form.getByRole("button", { name: "Insert", exact: true }).click();
    await paragraph.locator("span.keyseq").waitFor();
    assert(await selectText(paragraph, "finish.", false));
    await chooseCommand(page, "insert", "Insert inline element…");
    await form.getByLabel("Element type", { exact: true }).selectOption({ label: "Footnote" });
    await form.getByLabel("Footnote text", { exact: true }).fill("Keep a copy of the settings.");
    await form.getByRole("button", { name: "Insert", exact: true }).click();
    await paragraph.locator("sup.footnote").hover();
    await frame.getByRole("button", { name: "Edit inline element", exact: true }).click();
    const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
    assert.equal(await edit.getByLabel("Footnote text", { exact: true }).inputValue(), "Keep a copy of the settings.");
    await edit.getByLabel("Footnote text", { exact: true }).fill("Keep a backup.");
    await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
    const saved = (await save(page)).toString();
    assert.match(saved, /:experimental:/);
    assert.match(saved, /Press kbd:\[Ctrl\+S\] to finish\.footnote:\[Keep a backup\.\]/);
}

async function auditNamedFootnote(page) {
    const heading = "Reuse a named footnote";
    const original = documentBytes(heading, "", "Check the valve.\n\nReview the pressure.\n", "crlf");
    await open(page, "named-footnote", original, heading);
    const canvas = preview(page);
    const first = canvas.locator(".paragraph p").nth(0);
    const second = canvas.locator(".paragraph p").nth(1);
    const form = page.getByRole("form", { name: "Insert inline element", exact: true });
    const insert = async (target, text, type) => {
        assert(await selectText(target, text, false));
        await chooseCommand(page, "insert", "Insert inline element…");
        await form.getByLabel("Element type", { exact: true }).selectOption({ label: type });
    };
    await insert(first, "valve.", "Footnote");
    await form.getByLabel("Footnote text", { exact: true }).fill("Use the calibrated gauge.");
    await form.getByLabel("Footnote ID for reuse (optional)", { exact: true }).fill("gauge-check");
    await form.getByRole("button", { name: "Insert", exact: true }).click();
    await first.locator("sup.footnote").waitFor();
    await insert(second, "pressure.", "Reference to a footnote");
    await form.getByLabel("Existing target", { exact: true }).selectOption("gauge-check");
    await form.getByRole("button", { name: "Insert", exact: true }).click();
    await second.locator("sup.footnoteref").waitFor();
    await first.locator("[data-edit-inline-macro]").press("Alt+Enter");
    const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
    await edit.getByLabel("Footnote text", { exact: true }).fill("Use the calibrated digital gauge.");
    await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
    const changed = await save(page);
    assertSaved("rename the shared footnote text", documentBytes(heading, "", "Check the valve.footnote:gauge-check[Use the calibrated digital gauge.]\n\nReview the pressure.footnote:gauge-check[]\n", "crlf"), changed);
    await open(page, "named-footnote-reopened", changed, heading);
    const destination = await first.locator("sup a").getAttribute("href");
    assert.equal(await second.locator("sup a").getAttribute("href"), destination);
    await canvas.locator("#footnotes").getByText(/Use the calibrated digital gauge/).waitFor();
}

async function auditNotesAndIndex(page) {
    const heading = "Equipment handbook";
    const attributes = ":doctype: book\n:pdf-theme: default\n";
    const chapter = "== Inspect the assembly\n\n";
    const gauge = "Use the calibrated gauge.footnote:gauge[Gauge reference.]\n\n";
    const pressure = "Record pressure.footnote:pressure[Pressure reference.]\n\n";
    const reference = "Confirm the reading.footnote:gauge[]\n\n";
    const original = documentBytes(heading, attributes, chapter + gauge + pressure + reference + "== Subject index\n", "crlf");
    await open(page, "notes-and-index", original, heading);
    const canvas = preview(page);
    const gaugeLine = canvas.locator(".paragraph p").filter({hasText: "Use the calibrated gauge."});
    const pressureLine = canvas.locator(".paragraph p").filter({hasText: "Record pressure."});
    const reuseLine = canvas.locator(".paragraph p").filter({hasText: "Confirm the reading."});
    const noteNumber = (line) => line.locator("sup a").textContent();
    assert.equal(await noteNumber(gaugeLine), "1");
    assert.equal(await noteNumber(pressureLine), "2");
    await pressureLine.click();
    await page.getByText("Organize block", { exact: true }).click();
    await page.getByRole("button", { name: "Move block up", exact: true }).click();
    assert.equal(await noteNumber(pressureLine), "1");
    assert.equal(await noteNumber(gaugeLine), "2");
    assert.equal(await reuseLine.locator("sup a").getAttribute("href"), await gaugeLine.locator("sup a").getAttribute("href"));

    assert(await selectText(gaugeLine, "calibrated", true));
    await chooseCommand(page, "insert", "Insert inline element…");
    const inline = page.getByRole("form", { name: "Insert inline element", exact: true });
    await inline.getByLabel("Element type", { exact: true }).selectOption({ label: "Concealed index entry" });
    await inline.getByLabel("Index term", { exact: true }).fill("Calibration");
    await inline.getByLabel("Subentry (optional)", { exact: true }).fill("Gauges");
    await inline.getByLabel("Nested subentry (optional)", { exact: true }).fill("Digital");
    await inline.getByRole("button", { name: "Insert", exact: true }).click();
    await canvas.getByRole("heading", { name: "Subject index", exact: true }).click();
    await page.getByRole("button", { name: "Section properties", exact: true }).click();
    const section = page.getByRole("form", { name: "Section properties", exact: true });
    await section.getByLabel("Section style", { exact: true }).selectOption({ label: "Index" });
    await section.getByRole("button", { name: "Apply section style", exact: true }).click();
    const expected = documentBytes(heading, attributes, chapter + pressure
        + gauge.replace("the calibrated", "theindexterm:[Calibration, Gauges, Digital] calibrated")
        + reference + "[index]\n== Subject index\n", "crlf");
    const saved = await save(page);
    assertSaved("authored-subject-index-and-reordered-notes", expected, saved);
    const verify = async () => {
        const pages = await publishedPages(page);
        assert(pages.some(text => /Use the calibrated gauge\.[\s\S]*\[1\] Pressure reference\.[\s\S]*\[2\] Gauge reference\./.test(text)), `Published notes: ${JSON.stringify(pages)}`);
        assert(pages.some(text => /Subject index[\s\S]*Calibration[\s\S]*Gauges[\s\S]*Digital,?\s+\d+/.test(text)), `Published index: ${JSON.stringify(pages)}`);
    };
    await verify();
    await open(page, "notes-and-index-reopened", saved, heading);
    assert.equal(await noteNumber(gaugeLine), "2");
    assertSaved("reopen-subject-index-preserves-source", saved, await save(page));
    await verify();
}

async function auditGuiReferences(page) {
    const heading = "Refer to interface controls";
    const body = "Press shortcut. Use *Save* to commit. Open network settings. Select the status indicator.\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body);
    await open(page, "write-interface-controls", original, heading);
    const canvas = preview(page);
    const target = canvas.locator(".paragraph p").first();
    const form = page.getByRole("form", { name: "Insert inline element", exact: true });
    const insert = async (label, selection) => {
        assert(await selectText(target, selection, true));
        await chooseCommand(page, "insert", "Insert inline element…");
        await form.getByLabel("Element type", { exact: true }).selectOption({ label });
    };
    const submit = () => form.getByRole("button", { name: "Insert", exact: true }).click();
    await insert("Keyboard shortcut", "shortcut");
    await form.getByLabel("Keys (for example Ctrl+S)", { exact: true }).fill("Ctrl+S");
    await submit();
    await target.locator("span.keyseq").waitFor();
    await insert("Button name", "Save");
    await submit();
    await target.locator("b.button").getByText("Save", { exact: true }).waitFor();
    await insert("Menu path", "network settings");
    await form.getByLabel("Menu name", { exact: true }).fill("Settings");
    await form.getByLabel("Items separated by > (optional)", { exact: true }).fill("Tools > Network");
    await submit();
    const menu = target.locator("span.menuseq");
    await menu.getByText("Network", { exact: true }).waitFor();
    await insert("Icon", "status indicator");
    await form.getByLabel("Icon name", { exact: true }).fill("check");
    await form.getByLabel("Size (optional, for example 2x)", { exact: true }).fill("2x");
    await submit();
    const icon = target.locator("span.icon");
    const glyph = icon.locator('i[data-ade-icon-face="fas"] > .ade-icon-glyph');
    await glyph.waitFor();
    assert.equal(await glyph.textContent(), "\uF00C", "the canvas shows the publisher’s check glyph");
    const iconEditor = target.locator('[data-edit-inline-macro][aria-label="Icon check"]');
    await iconEditor.waitFor();
    assert.equal(await iconEditor.getAttribute("tabindex"), "0");
    assert.match(await iconEditor.ariaSnapshot(), /check/i);
    await iconEditor.press("Alt+Enter");
    const iconForm = page.getByRole("form", { name: "Edit icon", exact: true });
    assert.equal(await iconForm.getByLabel("Icon name", { exact: true }).inputValue(), "check");
    assert.equal(await iconForm.getByRole("combobox", { name: "Icon size", exact: true }).inputValue(), "2x");
    await page.keyboard.press("Escape");
    await iconForm.waitFor({ state: "hidden" });
    const changed = await save(page);
    assert.match(changed.toString(), /:experimental:/);
    assert.match(changed.toString(), /\*btn:\[Save\]\* to commit\. Open menu:Settings\[Tools > Network\]\. Select the icon:check\[2x\]\./);
    await open(page, "interface-controls-reopened", changed, heading);
    await target.locator('[aria-label="Menu path"]').press("Alt+Enter");
    const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
    await edit.getByLabel("Items separated by > (optional)", { exact: true }).fill("Tools > Devices");
    await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
    await menu.getByText("Devices", { exact: true }).waitFor();
    assertSaved("only the selected menu item changes", Buffer.from(changed.toString().replace("Tools > Network", "Tools > Devices")), await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /Ctrl\s*\+\s*S/);
        assert.match(printed, /\[\s*Save\s*\]/);
        assert.match(printed, /Settings\s*›\s*Tools\s*›\s*Devices/);
        assert(printed.includes("\uF00C"), "The selected publishing profile should render the check icon.");
    }
}

async function auditBibliography(page) {
    const heading = "Equipment bibliography";
    const body = "Read the reference .\n\n[bibliography]\n== Sources\n\n* Engine *handbook*.\n* Keep this entry.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const canvas = preview(page);
    const item = canvas.locator("ul.bibliography > li").first();
    const entry = page.getByRole("form", { name: "Bibliography entry", exact: true });
    const edit = async () => {
        await item.hover();
        await canvas.getByRole("button", { name: "Edit bibliography entry", exact: true }).click();
    };
    await open(page, "bibliography", original, heading);
    await edit();
    await entry.getByLabel("Citation ID", { exact: true }).fill("engine-guide");
    await entry.getByLabel("Display label", { exact: true }).fill("E1");
    await entry.getByRole("button", { name: "Apply bibliography entry", exact: true }).click();
    await entry.waitFor({ state: "hidden" });
    const main = canvas.getByText("Read the reference .", { exact: true });
    assert(await selectText(main, "Read the reference ", false));
    await chooseCommand(page, "insert", "Insert inline element…");
    const insert = page.getByRole("form", { name: "Insert inline element", exact: true });
    await insert.getByLabel("Element type", { exact: true }).selectOption({ label: "Citation" });
    await insert.getByLabel("Existing target", { exact: true }).selectOption({ label: "E1 · engine-guide" });
    await insert.getByRole("button", { name: "Insert", exact: true }).click();
    const citation = canvas.getByRole("link", { name: "[E1]", exact: true });
    assert.equal(await citation.getAttribute("href"), "#engine-guide");
    const cited = await save(page);
    const citedBody = body.replace("reference .", "reference <<engine-guide>>.").replace("* Engine", "* [[[engine-guide,E1]]] Engine");
    assertSaved("authored-bibliography-and-citation", documentBytes(heading, "", citedBody, "crlf"), cited);

    await open(page, "bibliography-reopened", cited, heading);
    await edit();
    assert.equal(await entry.getByLabel("Display label", { exact: true }).inputValue(), "E1");
    await entry.getByLabel("Citation ID", { exact: true }).fill("field-guide");
    await entry.getByLabel("Display label", { exact: true }).fill("F1");
    await entry.getByRole("button", { name: "Apply bibliography entry", exact: true }).click();
    assert.equal(await canvas.getByRole("link", { name: "[F1]", exact: true }).getAttribute("href"), "#field-guide");
    const renamed = documentBytes(heading, "", citedBody.replaceAll("engine-guide", "field-guide").replace(",E1", ",F1"), "crlf");
    assertSaved("rename-bibliography-and-retarget-citation", renamed, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-bibliography-rename", cited, await save(page));
}

async function auditInlineImage(page) {
    const heading = "Inline image layout";
    const body = "Read the *gauge* and image:inline-gauge.png[Gauge,40,20,role=quiet] before continuing.\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body);
    await page.route("**/inline-gauge.png", (route) => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
    await open(page, "inline-image", original, heading);
    const frame = preview(page);
    const image = frame.getByRole("img", { name: "Gauge", exact: true });
    const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
    const openImage = async () => {
        await image.hover();
        await frame.getByRole("button", { name: "Edit inline element", exact: true }).click();
        await edit.getByText("Image layout", { exact: true }).click();
    };
    await openImage();
    assert.equal(await edit.getByLabel("Width (px)", { exact: true }).inputValue(), "40");
    assert.equal(await edit.getByLabel("Height (px)", { exact: true }).inputValue(), "20");
    await edit.getByLabel("Width (px)", { exact: true }).fill("80");
    await edit.getByLabel("Height (px)", { exact: true }).fill("60");
    await edit.getByLabel("PDF width", { exact: true }).fill("64pt");
    await edit.getByLabel("Fit in PDF", { exact: true }).selectOption("none");
    await edit.getByLabel("Image tooltip", { exact: true }).fill("Check the gauge");
    await edit.getByLabel("Image link", { exact: true }).fill("guide.html");
    await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
    await edit.waitFor({ state: "hidden" });
    assert.equal(await image.getAttribute("width"), "80");
    assert.equal(await image.getAttribute("height"), "60");
    assert.equal(await image.getAttribute("title"), "Check the gauge");
    assert.equal(await image.evaluate((img) => img.closest("a")?.getAttribute("href")), "guide.html");
    const saved = await save(page);
    const macro = saved.toString().match(/image:inline-gauge\.png\[([^\]]+)\]/)?.[0];
    assert(macro, "Save must retain the inline image");
    assert.match(macro, /pdfwidth=64pt/);
    assert.match(macro, /fit=none/);
    assert.match(macro, /role=quiet/);
    assertSaved("inline-image-neighbors", documentBytes(heading, "", body.replace(/image:inline-gauge\.png\[[^\]]+\]/, macro)), saved);
    await open(page, "inline-image-reopened", saved, heading);
    await openImage();
    assert.equal(await edit.getByLabel("PDF width", { exact: true }).inputValue(), "64pt");
    assert.equal(await edit.getByLabel("Fit in PDF", { exact: true }).inputValue(), "none");
    await edit.getByLabel("Width (px)", { exact: true }).press("Escape");
    await edit.waitFor({ state: "hidden" });
    assertSaved("cancel-inline-image-edit", saved, await save(page));
}

async function auditInlineElementsInHeadingsAndCells(page) {
    const heading = "Equipment symbols";
    const body = "== Inspect the gauge\n\n[cols=\"1,1\"]\n|===\n|Keep *this* |Read the gauge\n|===\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    await page.route("**/inline-gauge.png", route => route.fulfill({ contentType: "image/png", body: Buffer.from(testPng, "base64") }));
    await open(page, "inline-in-headings-and-cells", original, heading);
    const canvas = preview(page);
    const section = canvas.getByRole("heading", { name: "Inspect the gauge", exact: true });
    const table = canvas.locator("table.tableblock");
    const form = page.getByRole("form", { name: "Insert inline element", exact: true });
    const insertIcon = async (target) => {
        assert(await selectText(target, "gauge", true));
        await chooseCommand(page, "insert", "Insert inline element…");
        await form.getByLabel("Element type", { exact: true }).selectOption({ label: "Inline image" });
        await form.getByLabel("Image path or URL", { exact: true }).fill("inline-gauge.png");
        await form.getByLabel("Description (optional)", { exact: true }).fill("Dial");
        await form.getByRole("button", { name: "Insert", exact: true }).click();
        await form.waitFor({state: "hidden"});
    };
    await insertIcon(section);
    await canvas.locator("h2").getByRole("img", { name: "Dial", exact: true }).waitFor();
    await insertIcon(table.getByText("Read the gauge", { exact: true }));
    await table.getByRole("img", { name: "Dial", exact: true }).waitFor();
    const updated = documentBytes(heading, "", body.replaceAll("the gauge", "the image:inline-gauge.png[Dial]"), "crlf");
    assertSaved("inline images in the correct heading and table cell", updated, await save(page));
    await open(page, "inline-in-structures-reopened", updated, heading);
    const cellImage = table.getByRole("img", { name: "Dial", exact: true });
    await cellImage.hover();
    await canvas.getByRole("button", { name: "Edit inline element", exact: true }).click();
    const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
    await edit.getByLabel("Description (optional)", { exact: true }).fill("Scale");
    await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
    await table.getByRole("img", { name: "Scale", exact: true }).waitFor();
    assertSaved("inline image edit affects its own cell only", Buffer.from(updated.toString().replace("Read the image:inline-gauge.png[Dial]", "Read the image:inline-gauge.png[Scale]")), await save(page));
}

async function auditListAttachments(page) {
    const heading = "List attachments";
    const original = documentBytes(heading, "", "* Set up the meter\n** Confirm the range\n* Record values\n");
    const frame = preview(page);
    await open(page, "list-attachments", original, heading);
    const parent = frame.locator(".ulist li").filter({ hasText: "Set up the meter" }).first();
    await parent.getByText("Set up the meter", { exact: true }).click();
    await page.getByRole("button", { name: "Insert in list item…", exact: true }).click();
    const insert = page.getByRole("form", { name: "Insert block", exact: true });
    await insert.getByLabel("Block type", { exact: true }).selectOption({ label: "Table" });
    await insert.getByLabel("Title", { exact: true }).fill("Expected readings");
    await insert.getByRole("button", { name: "Insert", exact: true }).click();
    await parent.locator("table.tableblock caption").getByText("Expected readings").waitFor();
    await parent.getByText("Set up the meter", { exact: true }).click();
    await page.getByRole("button", { name: "Insert image in list item…", exact: true }).click();
    const imageForm = page.getByRole("form", { name: "Insert image", exact: true });
    await imageForm.locator('input[type="file"]').setInputFiles({
        name: "meter.png", mimeType: "image/png", buffer: Buffer.from(testPng, "base64"),
    });
    await imageForm.getByText("meter.png", { exact: true }).waitFor();
    await imageForm.getByRole("button", { name: "Insert image", exact: true }).click();
    await parent.getByRole("img", { name: "meter", exact: true }).waitFor();
    const attached = await save(page);
    assert.match(attached.toString(), /\n\+\n\.Expected readings\n/);
    assert.match(attached.toString(), /\n\+\nimage::data:image\/png/);
    await open(page, "list-attachments-reopened", attached, heading);
    await parent.getByText("Set up the meter", { exact: true }).click();
    await page.getByRole("button", { name: "Move item down", exact: true }).click();
    const moved = await save(page);
    assert(moved.toString().indexOf("* Record values") < moved.toString().indexOf("* Set up the meter"));
    await parent.getByRole("img", { name: "meter", exact: true }).waitFor();
    await parent.locator("table").waitFor();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-move-list-attachments", attached, await save(page));
}

async function auditDeleteContinuedBlocks(page) {
    const heading = "Continued list contents";
    const note = "+\nAn attached note.\n";
    const code = "+\n[source,text,role=detail]\n----\nRead the meter.\n----\n";
    const remaining = "+\n.Remaining check\n[NOTE]\n====\nKeep this measurement.\n====\n";
    const intro = "* First item\n";
    const tail = "* Second item\n\nKeep this final paragraph.\n";
    const draft = (note, code) => documentBytes(heading, "", intro + note + code + remaining + tail, "crlf");
    const original = draft(note, code);
    const withoutCode = draft(note, "");
    const withoutBoth = draft("", "");
    const canvas = preview(page);
    const firstItem = canvas.locator(".ulist li").filter({ hasText: "First item" }).first();
    const deleteAction = canvas.getByRole("button", { name: "Delete block", exact: true });

    await open(page, "remove-continued-content", original, heading);
    await firstItem.getByText("Read the meter.", { exact: true }).hover();
    await deleteAction.click();
    await firstItem.getByText("Read the meter.", { exact: true }).waitFor({ state: "hidden" });
    await firstItem.getByText("Keep this measurement.", { exact: true }).waitFor();
    assertSaved("remove the listing and only its continuation", withoutCode, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("restore the listing and its continuation", original, await save(page));

    await open(page, "reopen-without-continued-listing", withoutCode, heading);
    const paragraph = firstItem.getByText("An attached note.", { exact: true });
    await paragraph.press("Alt+Shift+Enter");
    await paragraph.waitFor({ state: "hidden" });
    await firstItem.getByText("Keep this measurement.", { exact: true }).waitFor();
    await canvas.getByText("Second item", { exact: true }).waitFor();
    assertSaved("delete only the attached note", withoutBoth, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const pdf = (await publishedPages(page)).join("\n");
        assert.match(pdf, /First item[\s\S]*Keep this measurement\.[\s\S]*Second item/);
        assert.doesNotMatch(pdf, /Read the meter|An attached note/);
    }
}

async function auditDescriptionTerm(page) {
    const heading = "Description terms";
    const original = documentBytes(heading, "", "Valve:: Keeps pressure steady.\nGauge:: Displays pressure.\n");
    const frame = preview(page);
    await open(page, "description-term", original, heading);
    await frame.locator("dt").getByText("Valve", { exact: true }).hover();
    await frame.getByRole("button", { name: "Edit description term", exact: true }).click();
    const form = page.getByRole("form", { name: "Description term", exact: true });
    await form.getByLabel("Term", { exact: true }).fill("Regulating valve");
    await form.getByRole("button", { name: "Apply term", exact: true }).click();
    await frame.locator("dt").getByText("Regulating valve", { exact: true }).waitFor();
    const description = frame.getByText("Keeps pressure steady.", { exact: true });
    assert(await selectText(description, "steady", true));
    await page.keyboard.insertText("stable");
    const edited = await save(page);
    assertSaved("term-and-description", documentBytes(heading, "", "Regulating valve:: Keeps pressure stable.\nGauge:: Displays pressure.\n"), edited);
    await open(page, "description-term-reopened", edited, heading);
    await frame.locator("dt").getByText("Regulating valve", { exact: true }).waitFor();
}

async function auditDescriptionLayout(page) {
    const heading = "Description layouts";
    const original = documentBytes(heading, "", "Valve:: Keeps pressure steady.\nGauge:: Displays pressure.\n");
    const frame = preview(page);
    await open(page, "description-layout", original, heading);
    const wrapper = frame.locator("[data-edit-description-layout]");
    const form = page.getByRole("form", { name: "Description list layout", exact: true });
    const choose = async (option) => {
        await wrapper.press("Alt+Enter");
        await form.getByLabel("Layout", { exact: true }).selectOption(option);
        await form.getByRole("button", { name: "Apply layout", exact: true }).click();
        await form.waitFor({ state: "hidden" });
    };
    await choose("horizontal");
    await frame.locator(".hdlist").getByText("Valve", { exact: true }).waitFor();
    await choose("qanda");
    await frame.locator(".qlist").getByText("Valve", { exact: true }).waitFor();
    await frame.locator(".qlist").getByText("Valve", { exact: true }).hover();
    await frame.getByRole("button", { name: "Edit description term", exact: true }).click();
    const term = page.getByRole("form", { name: "Description term", exact: true });
    await term.getByLabel("Term", { exact: true }).fill("Control valve");
    await term.getByRole("button", { name: "Apply term", exact: true }).click();
    assert(await selectText(frame.getByText("Keeps pressure steady.", { exact: true }), "steady", true));
    await page.keyboard.insertText("stable");
    const changed = await save(page);
    assert.match(changed.toString(), /\[qanda\]\nControl valve:: Keeps pressure stable/);
    await open(page, "qanda-reopened", changed, heading);
    await frame.locator(".qlist").getByText("Control valve", { exact: true }).waitFor();
    await choose("vertical");
    await frame.locator("dl dt").getByText("Control valve", { exact: true }).waitFor();
}

async function auditBlockProperties(page) {
    const heading = "Block formatting";
    const old = documentBytes(heading, "", "Leave this paragraph.\n\nInspect the panel.\n\nKeep this paragraph.\n");
    await open(page, "block-properties", old, heading);
    const frame = preview(page);
    await frame.getByText("Inspect the panel.", { exact: true }).click();
    await page.getByRole("button", { name: "Block properties", exact: true }).click();
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    await form.getByLabel("Title", { exact: true }).fill("Inspection");
    await form.getByLabel("Anchor ID", { exact: true }).fill("inspection");
    await form.getByLabel("Style roles", { exact: true }).fill("inspection-note");
    await form.getByLabel("Text alignment", { exact: true }).selectOption("right");
    await form.getByLabel("Keep together in PDF", { exact: true }).check();
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    const block = frame.locator(".paragraph#inspection.text-right.inspection-note");
    await block.waitFor();
    await block.getByText("Inspection", { exact: true }).waitFor();
    const saved = (await save(page)).toString();
    assert.match(saved, /Leave this paragraph\.\n\n/);
    assert.match(saved, /Inspect the panel\.\n--\n\nKeep this paragraph\.\n/);
    assert.match(saved, /unbreakable/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("block-properties-undo", old, await save(page));
}

async function auditBlockSubstitutions(page) {
    const heading = "Substitution controls";
    const body = "Earlier paragraph.\n\n[.legacy]\nUse *bold* with {part-name}.\n\nKeep this paragraph.\n";
    const attributes = ":part-name: a gauge\n";
    const original = documentBytes(heading, attributes, body, "crlf");
    const canvas = preview(page);
    const target = canvas.locator(".paragraph.legacy p");
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    const show = async () => {
        await target.click();
        await page.getByRole("button", { name: "Block properties", exact: true }).click();
        await form.getByText("Text processing", { exact: true }).click();
    };
    await open(page, "block-substitutions", original, heading);
    await target.locator("strong").waitFor();
    await show();
    await form.getByLabel("Processing step", { exact: true }).selectOption("quotes");
    await form.getByLabel("Change", { exact: true }).selectOption("remove");
    await form.getByRole("button", { name: "Add processing step", exact: true }).click();
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    await target.getByText("Use *bold* with a gauge.", { exact: true }).waitFor();
    assert.equal(await target.locator("strong").count(), 0);
    const altered = documentBytes(heading, attributes, body.replace("[.legacy]", '[.legacy]\n[subs="-quotes"]'), "crlf");
    assertSaved("configure-block-substitutions", altered, await save(page));
    await open(page, "block-substitutions-reopened", altered, heading);
    await show();
    await form.getByText("Skip Inline formatting", { exact: true }).waitFor();
    await form.getByRole("button", { name: "Use default processing", exact: true }).click();
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    await target.locator("strong").waitFor();
    assertSaved("reset-block-substitutions", original, await save(page));
}

async function auditLiteralTextAndSymbols(page) {
    const heading = "Precisely written text";
    const original = documentBytes(heading, "", "Read input and 20C.\n\nKeep this paragraph.\n");
    const canvas = preview(page);
    const target = canvas.locator(".paragraph p").first();
    const insert = async (label) => {
        await chooseCommand(page, "insert", "Insert inline element…");
        const form = page.getByRole("form", { name: "Insert inline element", exact: true });
        await form.getByLabel("Element type", { exact: true }).selectOption({ label });
        return form;
    };
    await open(page, "literal-text-and-symbols", original, heading);
    assert(await selectText(target, "input", true));
    let form = await insert("Literal text");
    await form.getByLabel("Literal text", { exact: true }).fill("*x* < & ] {missing}");
    await form.getByRole("button", { name: "Insert", exact: true }).click();
    await target.getByText("*x* < & ] {missing}", { exact: true }).waitFor();
    assert(await selectText(target, "20", false));
    form = await insert("Special character");
    await form.getByLabel("Character", { exact: true }).selectOption("deg");
    await form.getByRole("button", { name: "Insert", exact: true }).click();
    await target.filter({hasText: "20°C"}).waitFor();
    const exported = await save(page);
    assert(exported.toString().includes("20{deg}C"), exported.toString());
    await open(page, "literal-text-and-symbols-reopened", exported, heading);
    const literal = target.locator('[aria-label="Literal text"][data-edit-inline-macro]');
    assert.equal(await literal.count(), 1, await target.evaluate(element => element.outerHTML));
    await literal.press("Alt+Enter");
    const edit = page.getByRole("form", { name: "Edit inline element", exact: true });
    assert.equal(await edit.getByLabel("Literal text", { exact: true }).inputValue(), "*x* < & ] {missing}");
    await edit.getByLabel("Literal text", { exact: true }).fill("*kept* & < > {missing}");
    await edit.getByRole("button", { name: "Apply inline changes", exact: true }).click();
    await target.getByText("*kept* & < > {missing}", { exact: true }).waitFor();
    assert.equal(await target.locator("strong").count(), 0);
    assert((await save(page)).toString().endsWith("\n\nKeep this paragraph.\n"));
}

async function auditMixedIndentLiteral(page) {
    const heading = "Equipment notes";
    const body = "First paragraph.\n\n[.technical]\n    Tool alpha  \n\t  Step beta\t\n  Gamma\n      Delta   \n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    await open(page, "mixed-indent-literal", original, heading);
    const literal = preview(page).locator(".literalblock pre");
    assert.equal(await literal.getAttribute("contenteditable"), "true");
    const before = await literal.innerText();
    assert(await selectText(literal, "beta", true));
    await page.keyboard.insertText("complete");
    const expected = documentBytes(heading, "", body.replace("Step beta", "Step complete"), "crlf");
    assertSaved("typing-in-a-mixed-indent-literal", expected, await save(page));

    await open(page, "mixed-indent-literal-save-and-reopen", expected, heading);
    assert(await selectText(literal, "Step", false));
    await page.keyboard.press("Enter");
    const split = documentBytes(heading, "", body.replace("Step beta", "Step\n\t  complete"), "crlf");
    assertSaved("split-literal-with-mixed-indent", split, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-splitting-mixed-indent", expected, await save(page));
    await open(page, "mixed-indent-literal-reopened", expected, heading);
    assert.equal(await literal.innerText(), before.replace("beta", "complete"));
    assertSaved("reopen-mixed-indent-literal", expected, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const pages = await publishedPages(page);
        assert(pages.some(text => /Tool alpha[\s\S]*Step complete[\s\S]*Gamma[\s\S]*Delta/.test(text)), JSON.stringify(pages));
    }
}

async function auditDocumentAttributes(page) {
    const heading = "Document variables";
    const original = documentBytes(heading, "", "Operate the {equipment-label}.\n");
    await open(page, "document-variables", original, heading);
    await chooseCommand(page, "document", "Document attributes");
    const form = page.getByRole("form", { name: "Document attributes", exact: true });
    await form.getByLabel("Name", { exact: true }).fill("equipment-label");
    await form.getByLabel("Value", { exact: true }).fill("Demo rig");
    await form.getByRole("button", { name: "Apply attribute", exact: true }).click();
    await preview(page).getByText("Operate the Demo rig.", { exact: true }).waitFor();
    const set = await save(page);
    assert.match(set.toString(), /:equipment-label: Demo rig/);
    assert.match(set.toString(), /Operate the \{equipment-label\}\./);
    await form.getByRole("combobox", { name: "Action", exact: true }).selectOption("unset");
    await form.getByRole("button", { name: "Apply attribute", exact: true }).click();
    assert.match((await save(page)).toString(), /:!?equipment-label!?:\n/);
    await form.getByRole("button", { name: "Close", exact: true }).click();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-attribute-disable", set, await save(page));
}

async function auditCondition(page) {
    const heading = "Equipment variants";
    const body = "Earlier paragraph.\n\nOptional assembly instructions.\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, ":assembly:\n", body);
    const text = preview(page).getByText("Optional assembly instructions.", { exact: true });
    const form = page.getByRole("form", { name: "Content condition", exact: true });
    const openCondition = async () => {
        await text.click();
        await page.getByText("Organize block", { exact: true }).click();
        await page.getByRole("button", { name: "Content condition", exact: true }).click();
    };
    await open(page, "content-condition", original, heading);
    await openCondition();
    await form.getByLabel("Attributes", { exact: true }).fill("assembly, supervisor");
    await form.getByRole("button", { name: "Apply condition", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    await text.waitFor();
    const conditioned = documentBytes(heading, ":assembly:\n", body.replace(
        "Optional assembly instructions.\n", "ifdef::assembly,supervisor[]\nOptional assembly instructions.\nendif::[]\n",
    ));
    assertSaved("authored-condition", conditioned, await save(page));
    await open(page, "content-condition-reopened", conditioned, heading);
    await openCondition();
    assert.equal(await form.getByLabel("Attributes", { exact: true }).inputValue(), "assembly, supervisor");
    await form.getByLabel("Condition matches", { exact: true }).selectOption("all");
    await form.getByRole("button", { name: "Apply condition", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    await text.waitFor({ state: "detached" });
    const both = Buffer.from(conditioned.toString().replace("assembly,supervisor[]", "assembly+supervisor[]"));
    assertSaved("disabled-condition-stays-in-source", both, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    await text.waitFor();
    await openCondition();
    await form.getByRole("button", { name: "Remove condition", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assertSaved("remove-condition-keeps-block", original, await save(page));
}

async function auditInactiveCondition(page) {
    const heading = "Inactive equipment variants";
    const body = "Earlier paragraph.\n\nifdef::supervisor[]\nOptional assembly instructions.\nendif::[]\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const text = preview(page).getByText("Optional assembly instructions.", { exact: true });
    const form = page.getByRole("form", { name: "Content condition", exact: true });
    const revealEditor = async () => {
        await chooseCommand(page, "review", "Content conditions…");
        const inactive = page.getByRole("region", { name: "Content conditions", exact: true });
        await inactive.getByRole("button", { name: "Optional assembly instructions.", exact: true }).click();
    };
    await open(page, "condition-inactive", original, heading);
    await text.waitFor({ state: "detached" });
    await revealEditor();
    assert.equal(await form.getByLabel("Attributes", { exact: true }).inputValue(), "supervisor");
    await form.getByLabel("Include block", { exact: true }).selectOption("unset");
    await form.getByRole("button", { name: "Apply condition", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    await text.waitFor();
    const visible = documentBytes(heading, "", body.replace("ifdef::", "ifndef::"), "crlf");
    assertSaved("conditionally-reveal-block", visible, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    await text.waitFor({ state: "detached" });
    await revealEditor();
    await form.getByRole("button", { name: "Remove condition", exact: true }).click();
    await text.waitFor();
    const plain = documentBytes(heading, "", body.replace("ifdef::supervisor[]\n", "").replace("endif::[]\n", ""), "crlf");
    assertSaved("remove-inactive-condition", plain, await save(page));
}

async function auditInclude(page) {
    const heading = "Included content";
    const body = "Earlier paragraph.\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const canvas = preview(page);
    await open(page, "file-include", original, heading);
    await canvas.getByText("Earlier paragraph.", { exact: true }).click();
    await chooseCommand(page, "insert", "Include file…");
    const insert = page.getByRole("form", { name: "Insert include", exact: true });
    await insert.getByLabel("File path or URL", { exact: true }).fill("../topics/pump.adoc");
    await insert.getByLabel("Tags", { exact: true }).fill("assembly");
    await insert.getByLabel("Heading offset", { exact: true }).fill("+1");
    await insert.getByRole("button", { name: "Insert include", exact: true }).click();
    await insert.waitFor({ state: "hidden" });
    const anchor = canvas.locator("a.include[data-edit-include]");
    await anchor.waitFor();
    const inserted = await save(page);
    assertSaved("insert-file-include", documentBytes(heading, "", body.replace(
        "Keep this paragraph.", "include::../topics/pump.adoc[tags=assembly,leveloffset=+1]\n\nKeep this paragraph.",
    ), "crlf"), inserted);
    await open(page, "file-include-reopened", inserted, heading);
    await anchor.press("Alt+Enter");
    const edit = page.getByRole("form", { name: "Edit include", exact: true });
    assert.equal(await edit.getByLabel("Heading offset", { exact: true }).inputValue(), "+1");
    await edit.getByLabel("Tags", { exact: true }).fill("");
    await edit.getByLabel("Line ranges", { exact: true }).fill("2..4");
    await edit.getByRole("button", { name: "Apply include changes", exact: true }).click();
    await edit.waitFor({ state: "hidden" });
    const changed = await save(page);
    assert.match(changed.toString(), /include::\.\.\/topics\/pump\.adoc\[[^\]]*lines=2\.\.4[^\]]*\]/);
    await anchor.hover();
    await canvas.getByRole("button", { name: "Edit include", exact: true }).click();
    await edit.getByRole("button", { name: "Remove include", exact: true }).click();
    await edit.waitFor({ state: "hidden" });
    assertSaved("remove-file-include", original, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-remove-file-include", changed, await save(page));
}

async function auditCommentedIncludes(page) {
    const heading = "Chapters";
    const source = documentBytes(heading, ":topics: parts\n", [
        "// Chapter", "// Assembly", "include::{topics}/pump.adoc[tag=assembly]", "<<<", "",
        "// Chapter", "include::{topics}/pump.adoc[tag=parts]",
        "// Next chapter", "include::{topics}/pump.adoc[tag=service]", "", "Keep this paragraph.", "",
    ].join("\n"), "crlf");
    await open(page, "commented-includes", source, heading);
    const frame = preview(page);
    const links = frame.locator("a.include");
    assert.deepEqual(await links.evaluateAll(all => all.map(a => a.dataset.editInclude)), ["6", "10", "12"]);
    const pageBreak = frame.locator('[data-edit-break="page"]');
    await pageBreak.waitFor({state: "attached"});
    await links.first().press("Alt+Enter");
    const edit = page.getByRole("form", {name: "Edit include", exact: true});
    const tags = edit.getByLabel("Tags", {exact: true});
    assert.equal(await tags.inputValue(), "assembly");
    await tags.fill("installation");
    await edit.getByRole("button", {name: "Apply include changes", exact: true}).click();
    const saved = await save(page);
    assertSaved("target the directive, preserving attached comments and page break",
        Buffer.from(source.toString().replace("tag=assembly", "tag=installation")), saved);
    await page.getByTitle("Undo (ctrl+Z)", {exact: true}).click();
    assertSaved("undo the change to the commented reference", source, await save(page));
    await open(page, "reopen-commented-includes", saved, heading);
    await pageBreak.waitFor({state: "attached"});
    await links.last().press("Alt+Enter");
    assert.equal(await tags.inputValue(), "service");
    await page.keyboard.press("Escape");
    assertSaved("cancel without changing either reference", saved, await save(page));
}

async function auditAdjacentIncludes(page) {
    const heading = "Adjacent include references";
    const source = documentBytes(heading, "", "link:../topics/pump.adoc[role=include]\ninclude::../topics/pump.adoc[tag=assembly]\ninclude::../topics/pump.adoc[tag=service]\n\nKeep this paragraph.\n", "crlf");
    await open(page, "adjacent-includes", source, heading);
    const links = preview(page).locator("a.include");
    assert.equal(await links.count(), 3);
    assert.equal(await links.nth(0).getAttribute("data-edit-include"), null);
    assert.equal(await links.nth(1).getAttribute("data-edit-include"), "4");
    assert.equal(await links.nth(2).getAttribute("data-edit-include"), "5");
    await links.nth(2).press("Alt+Enter");
    const edit = page.getByRole("form", { name: "Edit include", exact: true });
    assert.equal(await edit.getByLabel("Tags", { exact: true }).inputValue(), "service");
    await edit.getByLabel("Tags", { exact: true }).fill("maintenance");
    await edit.getByRole("button", { name: "Apply include changes", exact: true }).click();
    const changed = await save(page);
    assertSaved("edit-only-second-adjacent-include", Buffer.from(source.toString().replace("tag=service", "tag=maintenance")), changed);
    await open(page, "adjacent-includes-reopened", changed, heading);
    await links.nth(1).press("Alt+Enter");
    assert.equal(await edit.getByLabel("Tags", { exact: true }).inputValue(), "assembly");
}

async function auditFindReplace(page) {
    const heading = "Find and replace";
    const original = documentBytes(heading, "", "Valve left; valve right; VALVE spare.\n\nKeep the housing.\n");
    await open(page, "find-replace", original, heading);
    await page.getByRole("button", { name: "Find and replace…", exact: true }).click();
    const form = page.getByRole("form", { name: "Find and replace", exact: true });
    await form.getByLabel("Find", { exact: true }).fill("valve");
    await form.getByRole("button", { name: "Next match", exact: true }).click();
    await form.getByText("Match 1 of 3", { exact: true }).waitFor();
    await form.getByLabel("Replace with", { exact: true }).fill("Gauge");
    await form.getByRole("button", { name: "Replace match", exact: true }).click();
    const first = await save(page);
    assert.match(first.toString(), /Gauge left; valve right; VALVE spare\./);
    await form.getByRole("button", { name: "Replace all editable matches", exact: true }).click();
    await form.getByText("Replaced 2 matches.", { exact: true }).waitFor();
    const all = await save(page);
    assert.match(all.toString(), /Gauge left; Gauge right; Gauge spare\.\n\nKeep the housing\./);
    await form.getByRole("button", { name: "Close", exact: true }).click();
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-replace-all", first, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-replace-one", original, await save(page));
}

async function auditReplaceInSelection(page) {
    const heading = "Selection scope";
    const body = "Valve left, valve middle.\n\n*Valve* center, valve right.\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    await open(page, "replace-in-selection", original, heading);
    const paragraphs = preview(page).locator(".paragraph p");
    await dragBetweenText(page, paragraphs.first(), "Valve left, ".length, paragraphs.nth(1).locator("strong"), "Valve".length);
    await page.getByRole("button", { name: "Find and replace…", exact: true }).click();
    const form = page.getByRole("form", { name: "Find and replace", exact: true });
    await form.getByLabel("Find", { exact: true }).fill("valve");
    const next = form.getByRole("button", { name: "Next match", exact: true });
    await next.click();
    await next.click();
    await form.getByText("Match 2 of 4", { exact: true }).waitFor();
    await form.getByLabel("Limit to selection", { exact: true }).check();
    await form.getByLabel("Replace with", { exact: true }).fill("Gauge");
    await next.click();
    await form.getByText("Match 1 of 2", { exact: true }).waitFor();
    await form.getByRole("button", { name: "Replace match", exact: true }).click();
    await form.getByRole("button", { name: "Replace all editable matches", exact: true }).click();
    await form.getByText("Replaced one match.", { exact: true }).waitFor();
    const expected = documentBytes(heading, "", body.replace("valve middle", "Gauge middle").replace("*Valve* center", "*Gauge* center"), "crlf");
    const changed = await save(page);
    assertSaved("two-scoped-replacements", expected, changed);
    await open(page, "replace-in-selection-reopened", changed, heading);
    assert.equal(await preview(page).locator(".paragraph p strong").textContent(), "Gauge");
    await preview(page).getByText("Gauge center, valve right.", { exact: true }).waitFor();
}

async function auditTableStructure(page) {
    const heading = "Table structure";
    await open(page, "table-structure", documentBytes(heading, "", "[cols=\"1,1,1\"]\n|===\n| Alpha | Beta | Keep\n| One | Two | Three\n|===\n"), heading);
    const frame = preview(page);
    const table = frame.locator("table.tableblock");
    await table.getByText("Alpha", { exact: true }).click();
    await page.getByRole("button", { name: "Merge with next cell", exact: true }).click();
    const merged = table.locator('td[colspan="2"]');
    await merged.getByText("Alpha Beta", { exact: true }).waitFor();
    const across = await save(page);
    assert.match(across.toString(), /2\+\|[^\n]*Alpha Beta/);
    await merged.click();
    await page.getByRole("button", { name: "Split cell", exact: true }).click();
    await merged.waitFor({ state: "detached" });
    const rows = table.locator("tbody tr");
    assert.equal(await rows.first().locator("td").count(), 3);
    await rows.first().getByText("Alpha Beta", { exact: true }).click();
    await page.getByRole("button", { name: "Move row down", exact: true }).click();
    await rows.first().getByText("Three", { exact: true }).waitFor();
    await rows.last().getByText("Keep", { exact: true }).waitFor();
}

async function auditTableCells(page) {
    const heading = "Table cells";
    const original = documentBytes(heading, "", '[cols="1,1,1"]\n|===\n| Alpha | Beta | Bridge\n| One | Two | Bookmark\n|===\n\nIndependent paragraph.\n');
    await open(page, "table-cells", original, heading);
    const frame = preview(page);
    const table = frame.locator("table.tableblock");
    const alpha = table.getByRole("cell", { name: "Alpha", exact: true });
    const beta = table.getByRole("cell", { name: "Beta", exact: true });
    await alpha.click();
    await page.keyboard.press("Tab");
    assert(await beta.evaluate((cell) => cell === cell.ownerDocument.activeElement));
    await page.keyboard.press("Shift+Tab");
    assert(await alpha.evaluate((cell) => cell === cell.ownerDocument.activeElement));
    await page.getByRole("button", { name: "Cell properties", exact: true }).click();
    const form = page.getByRole("form", { name: "Cell properties", exact: true });
    await form.getByLabel("Horizontal alignment", { exact: true }).selectOption("right");
    await form.getByLabel("Vertical alignment", { exact: true }).selectOption("middle");
    await form.getByLabel("Cell style", { exact: true }).selectOption("strong");
    await form.getByRole("button", { name: "Apply cell properties", exact: true }).click();
    const strong = table.locator("td.halign-right.valign-middle strong");
    await strong.getByText("Alpha", { exact: true }).waitFor();
    assert(await selectText(strong, "Alpha", false), "The styled cell is read-only");
    await page.keyboard.insertText(" revised");
    await table.getByRole("cell", { name: "Bridge", exact: true }).click();
    await page.getByRole("button", { name: "Merge with cell below", exact: true }).click();
    const merged = table.locator('td[rowspan="2"]');
    await merged.getByText("Bridge Bookmark", { exact: true }).waitFor();
    const withSpan = await save(page);
    assert.match(withSpan.toString(), />\.\^s\|[^\n]*Alpha revised/);
    assert.match(withSpan.toString(), /\.2\+\|[^\n]*Bridge Bookmark/);
    await open(page, "table-span-reopened", withSpan, heading);
    await merged.getByText("Bridge Bookmark", { exact: true }).waitFor();
    await merged.click();
    await page.getByRole("button", { name: "Split cell", exact: true }).click();
    await merged.waitFor({ state: "detached" });
    assert.equal(await table.locator("tbody tr").last().locator("td").count(), 3);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-vertical-split", withSpan, await save(page));
}

async function auditTableColumns(page) {
    const heading = "Arrange table columns";
    const original = documentBytes(heading, "", '[cols="1,2",options="header"]\n|===\n| Part | Notes\n\n| Cabinet | Inspect\n| Bracket | Replace\n|===\n');
    await open(page, "table-columns", original, heading);
    const table = preview(page).locator("table.tableblock");
    await table.getByRole("columnheader", { name: "Notes", exact: true }).click();
    await page.getByRole("button", { name: "Move column left", exact: true }).click();
    assert.deepEqual(await table.locator("thead th").allTextContents(), ["Notes", "Part"]);
    assert.deepEqual(await table.locator("tbody tr").first().locator("td").allTextContents(), ["Inspect", "Cabinet"]);
    const moved = await save(page);
    assert.match(moved.toString(), /cols="2,1"/);
    await table.getByRole("columnheader", { name: "Part", exact: true }).click();
    await page.getByRole("button", { name: "Insert column before", exact: true }).click();
    assert.equal(await table.locator("thead th").count(), 3);
    await table.locator("thead th").nth(1).click();
    await page.getByRole("button", { name: "Delete column", exact: true }).click();
    assert.deepEqual(await table.locator("thead th").allTextContents(), ["Notes", "Part"]);
    assert.deepEqual(await table.locator("tbody tr").last().locator("td").allTextContents(), ["Replace", "Bracket"]);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assert.equal(await table.locator("thead th").count(), 3);
}

async function auditCompoundBlock(page) {
    const heading = "Block organization";
    const quote = '.Retain me\n[quote,A. Writer]\n____\nQuoted text.\n\nAnother paragraph.\n____';
    const original = documentBytes(heading, "", `First paragraph.\n\n${quote}\n\nFinal paragraph.\n`);
    await open(page, "block-organization", original, heading);
    const frame = preview(page);
    await frame.getByText("Quoted text.", { exact: true }).click();
    await page.getByText("Organize container", { exact: true }).click();
    await page.getByRole("button", { name: "Move container up", exact: true }).click();
    const moved = await save(page);
    assert(moved.toString().startsWith(`= ${heading}\n\n${quote}\n\nFirst paragraph.`));
    await frame.getByText("Another paragraph.", { exact: true }).click();
    await page.getByText("Organize container", { exact: true }).click();
    await page.getByRole("button", { name: "Delete container", exact: true }).click();
    await frame.locator(".quoteblock").waitFor({ state: "detached" });
    const removed = await save(page);
    assert.match(removed.toString(), /First paragraph\.\n\nFinal paragraph\./);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-container-delete", moved, await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-container-move", original, await save(page));
}

async function auditContainerStyle(page) {
    const heading = "Compound block styles";
    const body = "First paragraph.\n\n====\nContainer text.\n\n* Nested bullet\n====\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const canvas = preview(page);
    const paragraph = canvas.getByText("Container text.", { exact: true });
    await open(page, "container-style", original, heading);
    await paragraph.click();
    await page.getByRole("button", { name: "Container style", exact: true }).click();
    const form = page.getByRole("form", { name: "Container style", exact: true });
    assert.equal(await form.getByLabel("Container type", { exact: true }).inputValue(), "Example");
    await form.getByLabel("Container type", { exact: true }).selectOption("Warning");
    await form.getByRole("button", { name: "Apply container style", exact: true }).click();
    await canvas.locator(".admonitionblock.warning").getByText("Nested bullet", { exact: true }).waitFor();
    const warning = await save(page);
    assertSaved("convert-compound-container", documentBytes(heading, "", body.replace("====", "[WARNING]\n===="), "crlf"), warning);
    await open(page, "container-style-reopened", warning, heading);
    await paragraph.click();
    await page.getByText("Organize container", { exact: true }).click();
    await page.getByRole("button", { name: "Remove wrapper", exact: true }).click();
    await canvas.locator(".admonitionblock.warning").waitFor({ state: "detached" });
    await canvas.getByText("Nested bullet", { exact: true }).waitFor();
    assertSaved("unwrap-compound-container", documentBytes(heading, "", body.replaceAll("====\n", ""), "crlf"), await save(page));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-container-unwrap", warning, await save(page));
}

async function auditCompoundAdmonitions(page) {
    const heading = "Equipment reminders";
    const body = ".Pressure check\n[NOTE,role=field]\n====\nIsolate the power supply.\n\nCheck pressure at the gauge.\n\n* Record the pressure\n====\n\nKeep this note.\n";
    const authored = kind => documentBytes(heading, "", body.replace("[NOTE,", `[${kind.toUpperCase()},`), "crlf");
    const original = authored("Note");
    await open(page, "admonition-variants", original, heading);
    const canvas = preview(page);
    const text = canvas.getByText("Isolate the power supply.", { exact: true });
    const form = page.getByRole("form", { name: "Container style", exact: true });
    const edit = async kind => {
        await text.click();
        await page.getByRole("button", { name: "Container style", exact: true }).click();
        await form.getByLabel("Container type", { exact: true }).selectOption(kind);
        await form.getByRole("button", { name: "Apply container style", exact: true }).click();
        const block = canvas.locator(`.admonitionblock.field.${kind.toLowerCase()}`);
        await block.getByText("Pressure check", { exact: true }).waitFor();
        await block.getByText("Record the pressure", { exact: true }).waitFor();
        assertSaved(`restyle compound ${kind} while retaining all children`, authored(kind), await save(page));
    };
    for (const kind of ["Tip", "Caution", "Important", "Warning"]) await edit(kind);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo only the admonition type change", authored("Important"), await save(page));
    await page.getByTitle("Redo (ctrl+shift+Z)", { exact: true }).click();
    const warning = await save(page);
    assertSaved("redo the admonition type change", authored("Warning"), warning);
    await open(page, "compound-warning-reopened", warning, heading);
    const second = canvas.getByText("Check pressure at the gauge.", { exact: true });
    assert(await selectText(second, "gauge", true));
    await page.keyboard.insertText("regulator");
    const updated = Buffer.from(warning.toString().replace("at the gauge.", "at the regulator."));
    assertSaved("edit a reopened warning without touching its children", updated, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const published = (await publishedPages(page)).join("\n");
        assert.match(published, /Warning/i);
        assert.match(published, /Pressure check/);
        assert.match(published, /Check pressure at the regulator\./);
        assert.match(published, /Record the pressure/);
    }
}

async function auditClipboard(page) {
    const heading = "Clipboard";
    const original = documentBytes(heading, "", "Before placeholder after.\n\nAn independent paragraph.\n");
    await open(page, "clipboard", original, heading);
    const frame = preview(page);
    const originalParagraph = frame.getByText("Before placeholder after.", { exact: true });
    assert(await selectText(originalParagraph, "placeholder", true));
    await dispatchPaste(originalParagraph,
        "<p>A <strong>formatted</strong> paragraph.</p><ol><li>Numbered<ul><li>Nested bullet</li></ul></li></ol>",
        "A formatted paragraph.\n\nNumbered\nNested bullet");
    await frame.locator(".paragraph strong").getByText("formatted", { exact: true }).waitFor();
    await frame.locator("ol > li ul > li").getByText("Nested bullet", { exact: true }).waitFor();
    assert.match((await save(page)).toString(), /Before\n\nA \*{1,2}formatted\*{1,2} paragraph\.\n\n\. Numbered\n\*\* Nested bullet\n\nafter\./);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-structural-paste", original, await save(page));
    assert(await selectText(originalParagraph, "placeholder", true));
    await dispatchPaste(originalParagraph, "", "{literal}");
    await frame.getByText("Before {literal} after.", { exact: true }).waitFor();
    const plain = await save(page);
    await open(page, "plain-clipboard", plain, heading);
    await frame.getByText("Before {literal} after.", { exact: true }).waitFor();
}

async function auditQuoteAndCodePaste(page) {
    const heading = "Equipment notes";
    const body = "Replace this paragraph.\n\nAfter the excerpt.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const pasted = "[quote]\n____\nFirst **quoted** paragraph.\n\nSecond paragraph with a link:guide.html[guide].\n____\n\n[source,rust]\n-----\nfn main() {\n    let example = \"{unchanged}\";\n----\n}\n-----";
    const expected = documentBytes(heading, "", body.replace("Replace this paragraph.", pasted), "crlf");
    const canvas = preview(page);
    const quotation = canvas.locator(".quoteblock blockquote");
    const listing = canvas.locator(".listingblock pre");
    await open(page, "paste-quote-and-code", original, heading);
    const paragraph = canvas.getByText("Replace this paragraph.", { exact: true });
    assert(await selectText(paragraph, "Replace this paragraph.", true));
    const html = '<blockquote><p>First <strong>quoted</strong> paragraph.</p><p>Second paragraph with a <a href="guide.html">guide</a>.</p></blockquote>'
        + '<pre><code class="language-rust">fn main() {\n    let example = "{unchanged}";\n----\n}</code></pre>';
    await dispatchPaste(paragraph, html, "First quoted paragraph.\nSecond paragraph with a guide.\nfn main() {\n    let example = \"{unchanged}\";\n----\n}");
    await quotation.locator("strong").getByText("quoted", { exact: true }).waitFor();
    assert.equal(await quotation.getByRole("link", { name: "guide", exact: true }).getAttribute("href"), "guide.html");
    assert.equal(await listing.textContent(), 'fn main() {\n    let example = "{unchanged}";\n----\n}');
    assertSaved("paste a quotation and source listing as editable blocks", expected, await save(page));
    if (url.searchParams.has("pdf-preview")) {
        const printed = (await publishedPages(page)).join("\n");
        assert.match(printed, /First quoted paragraph\.[\s\S]*Second paragraph with a guide\.[\s\S]*fn main\(\) \{[\s\S]*\{unchanged\}[\s\S]*After the excerpt\./);
    }
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the entire quotation and source listing paste", original, await save(page));
    await open(page, "reopen-pasted-quote-and-code", expected, heading);
    await quotation.waitFor();
    assert.equal(await listing.getAttribute("contenteditable"), "true");
    assertSaved("reopen the pasted quotation and listing", expected, await save(page));
}

async function auditCopyAcrossParagraphs(page) {
    const heading = "Copy and paste across paragraphs";
    const body = "Read *the gauge*.\n\nReview link:guide.html[_the guide_].\n\nPaste here.\n";
    const original = documentBytes(heading, "", body);
    await open(page, "copy-formatted-paragraphs", original, heading);
    const canvas = preview(page);
    const paragraphs = canvas.locator(".paragraph p");
    await dragBetweenText(page, paragraphs.nth(1).locator("a em"), 9, paragraphs.first(), 0);
    const modifier = process.platform === "darwin" ? "Meta" : "Control";
    await page.keyboard.press(`${modifier}+c`);
    assert(await selectText(paragraphs.last(), "Paste here.", true));
    await page.keyboard.press(`${modifier}+v`);
    await paragraphs.nth(3).locator("a em").getByText("the guide", { exact: true }).waitFor();
    assert.equal(await paragraphs.nth(2).locator("strong").textContent(), "the gauge");
    assert.equal(await paragraphs.nth(3).locator("a").getAttribute("href"), "guide.html");
    const copied = await save(page);
    assert(copied.toString().startsWith(original.toString().replace("Paste here.\n", "")));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo multi-paragraph paste", original, await save(page));
    await open(page, "copied-paragraphs-reopened", copied, heading);
    assert.equal(await paragraphs.nth(3).locator("a").getAttribute("href"), "guide.html");
}

async function auditCutAcrossParagraphs(page) {
    const heading = "Cut text across paragraphs";
    const original = documentBytes(heading, "", "Before *selected* first.\n\nEnd here after.\n\nKeep this paragraph.\n", "crlf");
    await open(page, "cut-across-paragraphs", original, heading);
    const paragraphs = preview(page).locator(".paragraph p");
    await dragBetweenText(page, paragraphs.first(), "Before".length, paragraphs.nth(1), "End here".length);
    const modifier = process.platform === "darwin" ? "Meta" : "Control";
    await page.keyboard.press(`${modifier}+x`);
    await paragraphs.first().getByText("Before after.", { exact: true }).waitFor();
    const cut = await save(page);
    assertSaved("one source cut across paragraphs", documentBytes(heading, "", "Before after.\n\nKeep this paragraph.\n", "crlf"), cut);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the entire cut", original, await save(page));
    await open(page, "reopen-after-cut", cut, heading);
    await paragraphs.first().getByText("Before after.", { exact: true }).waitFor();
    await paragraphs.last().getByText("Keep this paragraph.", { exact: true }).waitFor();
}

async function dispatchPaste(target, html, text, file) {
    await target.evaluate((element, payload) => {
        const view = element.ownerDocument.defaultView;
        const clipboardData = new view.DataTransfer();
        if (payload.html) clipboardData.setData("text/html", payload.html);
        clipboardData.setData("text/plain", payload.text);
        if (payload.file) {
            const { name, mimeType, base64 } = payload.file;
            const bytes = Uint8Array.from(view.atob(base64), byte => byte.charCodeAt(0));
            clipboardData.items.add(new view.File([bytes], name, { type: mimeType }));
        }
        element.dispatchEvent(new view.ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData }));
    }, { html, text, file });
}

async function auditListProperties(page) {
    const heading = "List numbers";
    const original = documentBytes(heading, "", ". Gauge\n. Valve\n. Housing\n\nIndependent paragraph.\n");
    await open(page, "list-numbering", original, heading);
    const frame = preview(page);
    await frame.getByText("Valve", { exact: true }).click();
    await page.getByRole("button", { name: "List properties", exact: true }).click();
    const form = page.getByRole("form", { name: "List properties", exact: true });
    await form.getByLabel("Start at", { exact: true }).fill("7");
    await form.getByLabel("Count down", { exact: true }).check();
    await form.getByRole("button", { name: "Apply list properties", exact: true }).click();
    await frame.locator('ol[start="7"][reversed]').getByText("Valve", { exact: true }).waitFor();
    const edited = await save(page);
    assert.match(edited.toString(), /start="?7/);
    assert(edited.toString().includes(". Gauge\n. Valve\n. Housing\n\nIndependent paragraph."));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-list-properties", original, await save(page));
}

async function auditQuoteProperties(page) {
    const heading = "Quote properties";
    const body = '[quote,Author,Report,role=example]\n____\nQuoted passage.\n____\n';
    const original = documentBytes(heading, "", body);
    await open(page, "quote-properties", original, heading);
    const frame = preview(page);
    await frame.getByText("Quoted passage.", { exact: true }).click();
    await page.getByRole("button", { name: "Container properties", exact: true }).click();
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    assert.equal(await form.getByLabel("Attribution", { exact: true }).inputValue(), "Author");
    await form.getByLabel("Citation", { exact: true }).fill("Updated, revised report");
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    await frame.getByText("Updated, revised report", { exact: true }).waitFor();
    const saved = (await save(page)).toString();
    assert.match(saved, /Updated, revised report/);
    assert.match(saved, /role=example/);
    assert(saved.includes("____\nQuoted passage.\n____\n"));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-quote-properties", original, await save(page));
}

async function auditDocumentRevision(page) {
    const heading = "Revision metadata";
    const original = Buffer.from(`= ${heading}\nMara Lind <mara@example.invalid>\nv2.0, 2026-01-15: Draft\n:custom: retain\n\nBody text.\n`);
    await open(page, "revision-metadata", original, heading);
    await chooseCommand(page, "document", "Document settings");
    const form = page.getByRole("form", { name: "Document settings", exact: true });
    await form.getByText("Revision information", { exact: true }).click();
    assert.equal(await form.getByLabel("Revision number", { exact: true }).inputValue(), "2.0");
    assert.equal(await form.getByLabel("Revision date", { exact: true }).inputValue(), "2026-01-15");
    await form.getByLabel("Revision note", { exact: true }).fill("Published after review");
    await form.getByRole("button", { name: "Apply settings", exact: true }).click();
    const saved = await save(page);
    assertSaved("edit-revision-note", Buffer.from(original.toString().replace("Draft", "Published after review")), saved);
    await open(page, "revision-metadata-reopened", saved, heading);
    await chooseCommand(page, "document", "Document settings");
    await form.getByText("Revision information", { exact: true }).click();
    assert.equal(await form.getByLabel("Revision note", { exact: true }).inputValue(), "Published after review");
}

async function auditCodeProperties(page) {
    const heading = "Source code properties";
    const block = '.Example\n[source,text,role=detail]\n----\n  display status\n----\n';
    const original = documentBytes(heading, "", block + "\nKeep this paragraph.\n");
    const frame = preview(page);
    await open(page, "code-properties", original, heading);
    await frame.locator(".listingblock pre").click();
    await page.getByRole("button", { name: "Block properties", exact: true }).click();
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    assert.equal(await form.getByLabel("Language", { exact: true }).inputValue(), "text");
    await form.getByLabel("Language", { exact: true }).fill("shell");
    await form.getByLabel("Show line numbers", { exact: true }).check();
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    await frame.locator('pre code[data-lang="shell"]').getByText("display status").waitFor();
    const saved = (await save(page)).toString();
    assert.match(saved, /linenums/);
    assert.match(saved, /role=detail/);
    assert(saved.includes("\n----\n  display status\n----\n\nKeep this paragraph.\n"));
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-code-properties", original, await save(page));
}

async function auditSourceLineStart(page) {
    const heading = "Equipment script";
    const article = ':source-highlighter: rouge\n';
    const text = '.Setup example\n[source,ruby,linenums,role=detail,start = \'7\']\n----\n  valve = 4\n  puts valve\n  close valve\n----\n\nKeep this paragraph.\n';
    const original = documentBytes(heading, article, text, "crlf");
    const changed = documentBytes(heading, article, text.replace(
        "start = '7']\n", "start = '40']\n[highlight=\"41..42\"]\n",
    ), "crlf");
    const expectedReset = documentBytes(heading, article, text.replace(",start = '7'", ""), "crlf");
    const canvas = preview(page);
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    const number = form.getByLabel("First line number", { exact: true });
    const highlights = form.getByLabel("Highlighted line numbers", { exact: true });
    const openProperties = async () => {
        await canvas.locator(".listingblock pre").click();
        await page.getByRole("button", { name: "Block properties", exact: true }).click();
    };
    const commit = async () => {
        await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
        try {
            await form.waitFor({ state: "hidden" });
        } catch (error) {
            const details = await form.getByRole("alert").allTextContents();
            if (details.length) throw new Error(details.join("\n"), { cause: error });
            throw error;
        }
    };
    const checkPdf = async (start, highlighted = []) => {
        const pdf = await publishedPdf(page);
        const printed = extractPdfText(pdf);
        assert.match(printed, new RegExp(`^\\s*${start}\\s+valve = 4$`, "m"));
        assert.match(printed, new RegExp(`^\\s*${start + 1}\\s+puts valve$`, "m"));
        assert.match(printed, new RegExp(`^\\s*${start + 2}\\s+close valve$`, "m"));
        if (process.env.PDF_GEOMETRY_PYTHON) {
            const result = execFileSync(process.env.PDF_GEOMETRY_PYTHON, ["-c", `
from io import BytesIO
import json
import sys
from pypdf import PdfReader

covered = []
for page in PdfReader(BytesIO(sys.stdin.buffer.read())).pages:
    operations = page.get_contents().operations
    rectangles = [
        operations[i + 1][0]
        for i, (args, operator) in enumerate(operations[:-2])
        if operator == b'scn' and args == [1, 1, 0.8]
        and operations[i + 1][1] == b're' and operations[i + 2][1] == b'f'
    ]
    line_coordinates = []
    def record_line(text, _ctm, matrix, *_args):
        if text == 'valve':
            line_coordinates.append(matrix[4:6])
    page.extract_text(visitor_text=record_line)
    covered.extend(
        line for line, (x, y) in enumerate(line_coordinates)
        if any(left <= x <= left + width and bottom <= y <= bottom + height
               for left, bottom, width, height in rectangles)
    )
print(json.dumps(covered))
`], { input: pdf, encoding: "utf8" });
            assert.deepEqual(JSON.parse(result), highlighted);
        }
    };
    const checkCanvas = async (lines) => {
        if (!url.searchParams.has("canvas-highlight")) return;
        const code = canvas.locator(".listingblock pre code");
        const painted = await code.evaluate(element => {
            const window = element.ownerDocument.defaultView;
            const ranges = window.CSS.highlights.get("asciidoc-code-lines");
            return {
                text: ranges ? [...ranges].map(range => range.toString()) : [],
                background: window.getComputedStyle(element, "::highlight(asciidoc-code-lines)").backgroundColor,
            };
        });
        assert.deepEqual(painted.text, lines);
        if (lines.length > 0) assert.notEqual(painted.background, "rgba(0, 0, 0, 0)");
    };
    const checkLineNumbers = async (numbers) => {
        const gutter = canvas.locator("[data-edit-code-gutter]");
        const actual = await gutter.evaluate(element => {
            const view = element.ownerDocument.defaultView;
            const code = element.nextElementSibling.querySelector("code");
            return {
                numbers: element.getAttribute("data-edit-code-numbers").split("\n").map(Number),
                empty: element.textContent === "",
                hidden: element.getAttribute("aria-hidden"),
                lineHeight: view.getComputedStyle(element).lineHeight,
                codeLineHeight: view.getComputedStyle(code).lineHeight,
                visible: view.getComputedStyle(element, "::before").content !== "none",
            };
        });
        assert.deepEqual(actual.numbers, numbers);
        assert.equal(actual.empty, true);
        assert.equal(actual.hidden, "true");
        assert.equal(actual.lineHeight, actual.codeLineHeight);
        assert.equal(actual.visible, true);
    };

    await open(page, "source-block-numbering-start", original, heading);
    await checkLineNumbers([7, 8, 9]);
    await checkCanvas([]);
    await checkPdf(7);
    await openProperties();
    assert.equal(await number.inputValue(), "7");
    assert.equal(await highlights.inputValue(), "");
    await number.fill("40");
    await highlights.fill("42–41");
    await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
    await form.getByRole("alert").getByText(/ascending ranges/).waitFor();
    await highlights.fill("41–42");
    await commit();
    assertSaved("update the line-number start and the highlighted lines", changed, await save(page));
    await checkLineNumbers([40, 41, 42]);
    await checkCanvas(["  puts valve", "  close valve"]);
    await checkPdf(40, [1, 2]);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the source line start", original, await save(page));
    await open(page, "reopen-source-block-number-start", changed, heading);
    await checkLineNumbers([40, 41, 42]);
    await checkCanvas(["  puts valve", "  close valve"]);
    await openProperties();
    assert.equal(await number.inputValue(), "40");
    assert.equal(await highlights.inputValue(), "41..42");
    await number.fill("");
    await highlights.fill("");
    await commit();
    assertSaved("restore default source numbering and preserve the block", expectedReset, await save(page));
    await checkCanvas([]);
    await checkPdf(1);
    await checkLineNumbers([1, 2, 3]);
    assert(await selectText(canvas.locator(".listingblock pre code"), "valve = 4", false));
    await page.keyboard.press("Enter");
    await checkLineNumbers([1, 2, 3, 4]);
    const inserted = Buffer.from(expectedReset.toString().replace("valve = 4\r\n", "valve = 4\r\n\r\n"));
    assertSaved("a blank code line updates numbering without entering it in the source", inserted, await save(page));
    assert.match(extractPdfText(await publishedPdf(page)), /^\s*3\s+puts valve$/m);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    await checkLineNumbers([1, 2, 3]);
    assertSaved("undo the added line and its number", expectedReset, await save(page));
}

async function auditVerbatimFit(page) {
    const heading = "Equipment commands";
    const command = "first second third fourth fifth sixth seventh eighth ninth tenth eleventh twelfth final_marker";
    const blocks = [
        ["[source,text,role=detail]", "----", "open"],
        ["[listing,role=detail]", "----", "read"],
        ["[literal,role=detail]", "....", "save"],
    ];
    const draft = (fit) => documentBytes(heading, "", blocks.map(([attributes, delimiter, verb]) =>
        [attributes, ...(fit ? ["[%autofit]"] : []), delimiter, `${verb} ${command}`, delimiter].join("\n"),
    ).join("\n\n") + "\n\nLeave this paragraph.\n", "crlf");
    const original = draft(false);
    const fitted = draft(true);
    const canvas = preview(page);
    const form = page.getByRole("form", { name: "Block properties", exact: true });
    const fit = form.getByLabel("Shrink text to fit PDF page width", { exact: true });
    const openProperties = async (label) => {
        await canvas.locator("pre").filter({ hasText: `${label} ${command}` }).click();
        await page.getByRole("button", { name: "Block properties", exact: true }).click();
    };
    const setFit = async (value) => {
        await fit.setChecked(value);
        await form.getByRole("button", { name: "Apply block properties", exact: true }).click();
        await form.waitFor({ state: "hidden" });
    };
    const checkPrinting = async (wrap) => {
        const printed = (await publishedPages(page)).join("\n");
        for (const [,, verb] of blocks) {
            const fullLine = printed.split("\n").some(line => line.trim() === `${verb} ${command}`);
            assert.equal(fullLine, !wrap, `${verb} should ${wrap ? "wrap" : "fit"} in the PDF`);
        }
        assert.match(printed, /Leave this paragraph\./);
    };
    await open(page, "verbatim-fit", original, heading);
    await checkPrinting(true);
    for (const [,, verb] of blocks) {
        await openProperties(verb);
        assert.equal(await fit.isChecked(), false);
        await setFit(true);
    }
    assertSaved("fit every kind of verbatim block without changing its text", fitted, await save(page));
    await checkPrinting(false);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    const twoFitted = Buffer.from(fitted.toString().replace("[literal,role=detail]\r\n[%autofit]\r\n", "[literal,role=detail]\r\n"));
    assertSaved("undo only the last verbatim fit", twoFitted, await save(page));
    await open(page, "reopen-verbatim-fit", fitted, heading);
    for (const [,, verb] of blocks) {
        await openProperties(verb);
        assert.equal(await fit.isChecked(), true);
        await setFit(false);
    }
    assertSaved("clear width fitting for all three and preserve the original source", original, await save(page));
    await checkPrinting(true);
}

async function auditDocumentCodeFormatting(page) {
    const heading = "Equipment script defaults";
    const body = "[source%linenums]\n----\nputs valve\n----\n\nKeep this paragraph.\n";
    const original = documentBytes(heading, "", body, "crlf");
    const changed = documentBytes(heading, ":source-highlighter: rouge\n:source-language: ruby\n", body, "crlf");
    const settings = page.getByRole("form", { name: "Document settings", exact: true });
    const highlighter = settings.getByRole("combobox", { name: "Syntax highlighter", exact: true });
    const language = settings.getByLabel("Default code language", { exact: true });
    const openForm = async () => {
        await chooseCommand(page, "document", "Document settings");
        await settings.getByText("Code formatting", { exact: true }).click();
    };
    const apply = () => settings.getByRole("button", { name: "Apply settings", exact: true }).click();
    const numbered = /^\s*1\s+puts valve$/m;

    await open(page, "document-code-formatting", original, heading);
    assert.doesNotMatch((await publishedPages(page)).join("\n"), numbered);
    await openForm();
    await highlighter.selectOption("rouge");
    await language.fill("ruby");
    await apply();
    await preview(page).locator('.listingblock code[data-lang="ruby"]').waitFor();
    assertSaved("set syntax highlighting and the default language from the form", changed, await save(page));
    assert.match((await publishedPages(page)).join("\n"), numbered);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo the document code formatting", original, await save(page));
    await open(page, "reopen-code-formatting", changed, heading);
    await openForm();
    assert.equal(await highlighter.inputValue(), "rouge");
    assert.equal(await language.inputValue(), "ruby");
    await highlighter.selectOption("");
    await language.fill("");
    await apply();
    assertSaved("restore the publishing defaults", original, await save(page));
    assert.doesNotMatch((await publishedPages(page)).join("\n"), numbered);
}

async function auditSubtitle(page) {
    const heading = "Valve Manual:: Installation";
    const original = Buffer.from("= *Valve Manual*:: Installation\nMara Lind <mara@example.invalid>\nv2.0, 2026-01-15: Draft\n:title-separator: ::\n\nBody text.\n");
    await open(page, "subtitle", original, heading);
    await chooseCommand(page, "document", "Document settings");
    const form = page.getByRole("form", { name: "Document settings", exact: true });
    assert.equal(await form.getByLabel("Title", { exact: true }).inputValue(), "Valve Manual");
    assert.equal(await form.getByLabel("Subtitle", { exact: true }).inputValue(), "Installation");
    await form.getByLabel("Subtitle", { exact: true }).fill("Field installation");
    await form.getByRole("button", { name: "Apply settings", exact: true }).click();
    const changed = await save(page);
    assertSaved("subtitle-only", Buffer.from(original.toString().replace(":: Installation", ":: Field installation")), changed);
    await open(page, "subtitle-reopened", changed, "Valve Manual:: Field installation");
    await chooseCommand(page, "document", "Document settings");
    assert.equal(await form.getByLabel("Subtitle", { exact: true }).inputValue(), "Field installation");
}

async function auditCallouts(page) {
    const heading = "Numbered code callouts";
    const original = documentBytes(heading, "", "[source,text]\n----\nopen cabinet\nread gauge\nclose cabinet\n----\n\nKeep this paragraph.\n");
    const frame = preview(page);
    await open(page, "code-callouts", original, heading);
    assert.equal(await page.locator("textarea.source").isVisible(), false);
    const code = frame.locator(".listingblock pre");
    const form = page.getByRole("form", { name: "Code callouts", exact: true });
    const openAt = async (text) => {
        assert(await selectText(code, text, false), `Code line is not editable: ${text}`);
        await page.getByRole("button", { name: "Callouts", exact: true }).click();
        await form.waitFor();
    };
    const add = async (codeLine, explanation) => {
        await openAt(codeLine);
        await form.getByLabel("Explanation", { exact: true }).fill(explanation);
        await form.getByRole("button", { name: "Add callout", exact: true }).click();
        await frame.locator(".colist").getByText(explanation, { exact: true }).waitFor();
    };
    await add("open cabinet", "Open the access panel.");
    await add("read gauge", "Record the displayed pressure.");
    await openAt("close cabinet");
    await form.getByLabel("Callout", { exact: true }).selectOption("1");
    assert.equal(await form.getByLabel("Explanation", { exact: true }).inputValue(), "Open the access panel.");
    await form.getByRole("button", { name: "Move marker to this line", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assert.match((await save(page)).toString(), /open cabinet\nread gauge <2>\nclose cabinet <1>/);
    await openAt("close cabinet");
    await form.getByLabel("Callout", { exact: true }).selectOption("1");
    await form.getByRole("button", { name: "Move later", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    const moved = await save(page);
    assert.match(moved.toString(), /read gauge <1>\nclose cabinet <2>\n----\n<1> Record the displayed pressure\.\n<2> Open the access panel\./);
    await openAt("close cabinet");
    await form.getByLabel("Callout", { exact: true }).selectOption("2");
    await form.getByLabel("Explanation", { exact: true }).fill("Close the access panel.");
    await form.getByRole("button", { name: "Save explanation", exact: true }).click();
    await frame.locator(".colist").getByText("Close the access panel.", { exact: true }).waitFor();
    const edited = await save(page);
    await open(page, "code-callouts-reopened", edited, heading);
    await frame.locator(".colist").getByText("Close the access panel.", { exact: true }).waitFor();
    await openAt("read gauge");
    await form.getByLabel("Callout", { exact: true }).selectOption("1");
    await form.getByRole("button", { name: "Remove callout", exact: true }).click();
    await form.waitFor({ state: "hidden" });
    assert.match((await save(page)).toString(), /read gauge\nclose cabinet <1>\n----\n<1> Close the access panel\.\n\nKeep this paragraph/);
    await page.getByTitle("Undo (ctrl+Z)", { exact: true }).click();
    assertSaved("undo-callout-removal", edited, await save(page));
}

async function auditTableImports(page) {
    const frame = preview(page);
    const cases = [
        { format: "csv", data: 'Part,Status\n"Plate, small",Ready', part: "Plate, small" },
        { format: "tsv", data: "Part\tStatus\nCabinet\tReady", part: "Cabinet" },
        { format: "dsv", data: "Part;Status\nHeatsink;Ready", part: "Heatsink", separator: ";" },
        { format: "psv", data: "Part|Status\nShield|Ready", part: "Shield" },
    ];
    for (const { format, part, data, separator } of cases) {
        const heading = `Table import ${format}`;
        const original = documentBytes(heading, "", "Keep this paragraph.\n");
        await open(page, `table-import-${format}`, original, heading);
        assert.equal(await page.locator("textarea.source").isVisible(), false);
        await frame.getByText("Keep this paragraph.", { exact: true }).click();
        await chooseCommand(page, "insert", "Insert block…");
        const form = page.getByRole("form", { name: "Insert block", exact: true });
        await form.getByLabel("Block type", { exact: true }).selectOption({ label: "Table" });
        await form.getByLabel("Table data", { exact: true }).selectOption(format);
        await form.getByLabel("Title", { exact: true }).fill("Parts");
        if (separator) await form.getByLabel("Separator", { exact: true }).fill(separator);
        const tableData = form.getByLabel("Paste table data", { exact: true });
        if (format === "csv") {
            await form.locator('input[type="file"]').setInputFiles({ name: "parts.csv", mimeType: "text/csv", buffer: Buffer.from(data) });
            await page.waitForFunction(
                (expected) => document.querySelector('form[aria-label="Insert block"] textarea')?.value === expected,
                data,
            );
        } else {
            await tableData.fill(data);
        }
        await form.getByRole("button", { name: "Insert", exact: true }).click();
        const table = frame.locator("table.tableblock");
        await table.getByRole("columnheader", { name: "Status", exact: true }).waitFor();
        const cell = table.getByRole("cell", { name: part, exact: true });
        assert(await selectText(cell, part, false), "Imported cells are read-only");
        await page.keyboard.insertText(" revised");
        const edited = await save(page);
        await open(page, `table-reopen-${format}`, edited, heading);
        await table.getByRole("cell", { name: `${part} revised`, exact: true }).waitFor();
        await frame.getByText("Keep this paragraph.", { exact: true }).waitFor();
    }
}

async function auditEquation(page) {
    const heading = "Equation properties";
    const original = documentBytes(heading, "", "The relation is shown below.\n\nKeep this paragraph.\n");
    const frame = preview(page);
    await open(page, "equation", original, heading);
    await frame.getByText("The relation is shown below.", { exact: true }).click();
    await chooseCommand(page, "insert", "Insert equation…");
    const insert = page.getByRole("form", { name: "Insert equation", exact: true });
    await insert.getByLabel("Title", { exact: true }).fill("Power relation");
    await insert.getByLabel("Notation", { exact: true }).selectOption("asciimath");
    await insert.getByLabel("Alignment", { exact: true }).selectOption("center");
    await insert.getByLabel("Expression", { exact: true }).fill("P = V * I");
    await insert.getByRole("button", { name: "Insert equation", exact: true }).click();
    const formula = frame.locator(".stemblock");
    await formula.getByText("Power relation", { exact: true }).waitFor();
    await formula.press("Alt+Enter");
    const edit = page.getByRole("form", { name: "Edit equation", exact: true });
    assert.equal(await edit.getByLabel("Expression", { exact: true }).inputValue(), "P = V * I");
    await edit.getByLabel("Notation", { exact: true }).selectOption("latexmath");
    await edit.getByLabel("Expression", { exact: true }).fill("P = V \\cdot I");
    await edit.getByRole("button", { name: "Apply equation changes", exact: true }).click();
    const saved = await save(page);
    assert.match(saved.toString(), /:stem:\n/);
    assert.match(saved.toString(), /latexmath[^\n]*\n\+{4,}\nP = V \\cdot I\n\+{4,}\n\nKeep this paragraph\./);
    await open(page, "equation-reopened", saved, heading);
    await formula.press("Alt+Enter");
    assert.equal(await edit.getByLabel("Expression", { exact: true }).inputValue(), "P = V \\cdot I");
    assert.equal(await edit.getByLabel("Notation", { exact: true }).inputValue(), "latexmath");
}

async function auditExplicitListInsert(page) {
    const heading = "Explicit numbered steps";
    const original = documentBytes(heading, "", "1. Open cabinet\n2. Close cabinet\n\nKeep this paragraph.\n");
    const frame = preview(page);
    await open(page, "insert-explicit-item", original, heading);
    await frame.getByText("Open cabinet", { exact: true }).click();
    await page.getByRole("button", { name: "Insert item after", exact: true }).click();
    const newItem = frame.locator("ol > li:nth-child(2) > p");
    assert(await newItem.evaluate(p => p.ownerDocument.activeElement === p && p.isContentEditable && !p.textContent),
        "the empty numbered item has the caret and does not add placeholder words");
    await page.keyboard.insertText("Check the gauge");
    await frame.getByText("Check the gauge", { exact: true }).waitFor();
    const edited = await save(page);
    assert.match(edited.toString(), /1\. Open cabinet\n2\. Check the gauge\n3\. Close cabinet\n\nKeep this paragraph\./);
    await open(page, "insert-explicit-item-reopened", edited, heading);
    await frame.locator("ol > li:nth-child(2)").getByText("Check the gauge", { exact: true }).waitFor();
}

function showDifference(id, expected, actual) {
    const wanted = expected.toString("utf8");
    const saved = actual.toString("utf8");
    let offset = 0;
    const length = Math.min(wanted.length, saved.length);
    while (offset < length && wanted[offset] === saved[offset]) offset += 1;
    const snippet = (value) => JSON.stringify(value.slice(Math.max(0, offset - 20), offset + 60));
    console.log(`${id} differs near character ${offset + 1}`);
    console.log(`  expected ${snippet(wanted)}`);
    console.log(`  saved    ${snippet(saved)}`);
}
