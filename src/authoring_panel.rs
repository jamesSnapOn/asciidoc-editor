//! Input fields for visual block insertion.

use leptos::{html, prelude::*};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlTemplateElement, KeyboardEvent};

use crate::authoring::BlockKind;
use crate::block_properties::{BlockProperties, SUBSTITUTION_STEPS};
use crate::callout_edit::{self, CalloutItem, Direction};
use crate::document_settings::{
    DocumentFormatting, HeaderAttribute, PAPER_SIZES, TableDefault, paper_dimensions,
};
use crate::inline_authoring::{InlineFields, InlineKind, SharedFootnoteText};
use crate::inline_image::{FigurePlacement, InlineImageProperties};
use crate::inline_image_panel::{InlineImageFields, TemplateImageFrame};
use crate::list_edit::{
    DescriptionLayout, DescriptionSettings, ListProperties, ORDERED_STYLES, UNORDERED_STYLES,
};
use crate::source::{ImageLayout, PDF_WIDTH_UNITS, split_print_width};
use crate::storage;
use crate::table_edit::TableProperties;
use crate::table_import::{self, ImportFormat};
use crate::table_structure::CellFormatting;

pub(crate) fn focus_panel() -> NodeRef<html::Form> {
    let panel = NodeRef::<html::Form>::new();
    Effect::new(move |_| {
        if let Some(panel) = panel.get()
            && let Ok(Some(control)) = panel.query_selector("[data-panel-focus]:not(:disabled)")
            && let Ok(control) = control.dyn_into::<web_sys::HtmlElement>()
        {
            let _ = control.focus();
        }
    });
    panel
}

#[component]
pub(crate) fn LinkBehaviorFields(
    behavior: RwSignal<crate::link_edit::LinkBehavior>,
) -> impl IntoView {
    let standard = [
        ("", "Current tab"),
        ("_blank", "New tab"),
        ("_self", "Current frame"),
        ("_parent", "Parent frame"),
        ("_top", "Top-level window"),
    ];
    let named = move || {
        behavior.with(|behavior| !standard.iter().any(|(value, _)| *value == behavior.window))
    };
    view! {
        <details class="document-layout">
            <summary class="button">"Link behavior"</summary>
            <div class="document-layout-fields">
                <label>"Open link in"
                    <select aria-label="Open link in" on:change=move |event| {
                        let requested = event_target_value(&event);
                        behavior.update(|behavior| behavior.window = if requested == "named" {
                            "reference".into()
                        } else { requested });
                    }>
                        {standard.into_iter().map(|(value, label)| view! {
                            <option value=value selected=move || behavior.with(|behavior| behavior.window == value)>{label}</option>
                        }).collect_view()}
                        <option value="named" selected=named>"Named window"</option>
                    </select>
                </label>
                <Show when=named>
                    <label>"Window name"
                        <input type="text" prop:value=move || behavior.with(|behavior| behavior.window.clone())
                            on:input=move |event| behavior.update(|behavior| behavior.window = event_target_value(&event)) />
                    </label>
                </Show>
                <label>"Link tooltip"
                    <input type="text" prop:value=move || behavior.with(|behavior| behavior.tooltip.clone())
                        on:input=move |event| behavior.update(|behavior| behavior.tooltip = event_target_value(&event)) />
                </label>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || behavior.with(|behavior| behavior.nofollow)
                        on:change=move |event| behavior.update(|behavior| behavior.nofollow = event_target_checked(&event)) />
                    "Discourage search engines from following"
                </label>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || behavior.with(|behavior| behavior.noopener || behavior.window == "_blank")
                        disabled=move || behavior.with(|behavior| behavior.window == "_blank")
                        on:change=move |event| behavior.update(|behavior| behavior.noopener = event_target_checked(&event)) />
                    "Keep the linked window independent"
                </label>
            </div>
        </details>
    }
}

#[component]
pub fn InsertBlockPanel(
    position: String,
    managed: bool,
    native_compound: bool,
    insert: Callback<String, Result<(), String>>,
    cancel: Callback<()>,
    #[prop(optional)] project_media_owner: Option<Signal<Option<String>>>,
    #[prop(optional)] select_project_media: Option<Callback<String, Result<String, String>>>,
) -> impl IntoView {
    let kind = RwSignal::new(BlockKind::Paragraph);
    let title = RwSignal::new(String::new());
    let primary = RwSignal::new(String::new());
    let body = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let import = RwSignal::new(None::<ImportFormat>);
    let data = RwSignal::new(String::new());
    let separator = RwSignal::new(String::new());
    let header = RwSignal::new(true);
    let file = NodeRef::<leptos::html::Input>::new();
    let importing = move || kind.get() == BlockKind::Table && import.with(Option::is_some);
    view! {
        <form class="panel authoring-panel" aria-label="Insert block" node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                let selected = kind.get_untracked();
                let title = title.get_untracked();
                let block = match import.get_untracked().filter(|_| selected == BlockKind::Table) {
                    Some(format) => imported_table(
                        format, &data.get_untracked(), &title, header.get_untracked(), &separator.get_untracked(),
                    ),
                    None => selected.block(&title, &primary.get_untracked(), &body.get_untracked()).map_err(str::to_string),
                };
                let result = block.and_then(|block| insert.run(block));
                match result {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <p class="authoring-position">{position}</p>
            <label>
                "Block type"
                <select aria-label="Block type" data-panel-focus=""
                    on:change=move |event| {
                        let index = event_target_value(&event).parse::<usize>().ok();
                        if let Some(selected) = index.and_then(|index| BlockKind::ALL.get(index).copied()) {
                            kind.set(selected);
                            primary.set(if selected == BlockKind::Table { "2".into() } else { String::new() });
                            body.set(if selected == BlockKind::Table { "2".into() } else { String::new() });
                            error.set(None);
                        }
                    }
                >
                    {BlockKind::ALL.into_iter().enumerate().filter(|(_, block)| {
                        (!managed || *block != BlockKind::Contents)
                            && (!native_compound || matches!(block,
                                BlockKind::Paragraph | BlockKind::Bullets | BlockKind::Steps |
                                BlockKind::Note | BlockKind::Tip | BlockKind::Important |
                                BlockKind::Caution | BlockKind::Warning | BlockKind::Quote |
                                BlockKind::Example | BlockKind::Collapsible | BlockKind::Sidebar |
                                BlockKind::Open
                            ))
                    }).map(|(index, block)| {
                        view! { <option value=index.to_string()>{block.label()}</option> }
                    }).collect_view()}
                </select>
            </label>
            <Show when=move || !matches!(kind.get(), BlockKind::Contents | BlockKind::PlainPassthrough)>
                <label>
                    "Title"
                    <input type="text" prop:value=title on:input=move |event| title.set(event_target_value(&event)) />
                </label>
            </Show>
            <Show when=move || kind.get() == BlockKind::PlainPassthrough>
                <p>"Enter plain text that appears the same in the canvas and PDF."</p>
            </Show>
            <Show when=move || kind.get() == BlockKind::Table>
                <label>"Table data"
                    <select aria-label="Table data" on:change=move |event| {
                        import.set(match event_target_value(&event).as_str() {
                            "csv" => Some(ImportFormat::Csv),
                            "tsv" => Some(ImportFormat::Tsv),
                            "dsv" => Some(ImportFormat::Dsv),
                            "psv" => Some(ImportFormat::Psv),
                            _ => None,
                        });
                        separator.set(String::new());
                        error.set(None);
                    }>
                        <option value="" selected=move || import.with(Option::is_none)>"Blank table"</option>
                        <option value="csv" selected=move || import.get() == Some(ImportFormat::Csv)>"Comma separated (CSV)"</option>
                        <option value="tsv" selected=move || import.get() == Some(ImportFormat::Tsv)>"Tab separated (TSV)"</option>
                        <option value="dsv" selected=move || import.get() == Some(ImportFormat::Dsv)>"Custom separator (DSV)"</option>
                        <option value="psv" selected=move || import.get() == Some(ImportFormat::Psv)>"Pipe separated (PSV)"</option>
                    </select>
                </label>
            </Show>
            <Show when=importing>
                <Show when=move || import.get() == Some(ImportFormat::Dsv)>
                    <label>"Separator"
                        <input type="text" placeholder=":" prop:value=separator on:input=move |event| separator.set(event_target_value(&event)) />
                    </label>
                </Show>
                <label class="table-option">
                    <input type="checkbox" prop:checked=header on:change=move |event| header.set(event_target_checked(&event)) />
                    "First row contains headings"
                </label>
                <button class="button" type="button" on:click=move |_| {
                    if let Some(input) = file.get() { input.click(); }
                }>"Choose data file…"</button>
                <input type="file" accept=".csv,.tsv,.dsv,.psv,.txt,text/plain,text/csv,text/tab-separated-values" node_ref=file
                    on:change=move |event| {
                        let input: web_sys::HtmlInputElement = event_target(&event);
                        if let Some(file) = input.files().and_then(|files| files.get(0))
                            && storage::read_file(&file, move |contents| { data.try_set(contents); }).is_none()
                        {
                            error.set(Some("Could not read the data file.".into()));
                        }
                        input.set_value("");
                    } />
                <label class="authoring-body">"Paste table data"
                    <textarea rows="4" prop:value=data on:input=move |event| data.set(event_target_value(&event))></textarea>
                </label>
            </Show>
            {move || (!importing()).then(|| kind.get().primary_label()).flatten().map(|label| view! {
                <label>
                    {label}
                    <input type=if kind.get() == BlockKind::Table { "number" } else { "text" }
                        min="1" prop:value=primary on:input=move |event| primary.set(event_target_value(&event)) />
                </label>
            })}
            {move || {
                use crate::pdf_preview::ProjectFileKind;
                let owner = (!managed).then(|| project_media_owner?.get()).flatten()?;
                let select_project_media = select_project_media?;
                let (kind, label) = match kind.get() {
                    BlockKind::Audio => (ProjectFileKind::Audio, "Choose project audio…"),
                    BlockKind::Video => (ProjectFileKind::Video, "Choose project video…"),
                    _ => return None,
                };
                Some(view! {
                    <crate::include_panel::ProjectAssetPicker owner kind label
                        choose=Callback::new(move |path| match select_project_media.run(path) {
                            Ok(target) => {
                                primary.set(target);
                                error.set(None);
                            }
                            Err(message) => error.set(Some(message)),
                        }) />
                })
            }}
            {move || (!importing()).then(|| kind.get().body_label()).flatten().map(|label| view! {
                <label class=if kind.get() == BlockKind::Table { "" } else { "authoring-body" }>
                    {label}
                    <Show when=move || kind.get() == BlockKind::Table fallback=move || view! {
                        <textarea rows="4" prop:value=body on:input=move |event| body.set(event_target_value(&event))></textarea>
                    }>
                        <input type="number" min="1" prop:value=body on:input=move |event| body.set(event_target_value(&event)) />
                    </Show>
                </label>
            })}
            <div class="authoring-actions">
                <button class="button" type="submit">"Insert"</button>
                <button class="button" type="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            </div>
            {move || error.get().map(|error| view! { <p class="authoring-error" role="alert">{error}</p> })}
        </form>
    }
}

fn imported_table(
    format: ImportFormat,
    data: &str,
    title: &str,
    header: bool,
    separator: &str,
) -> Result<String, String> {
    let title = title.trim();
    if title.contains(['\n', '\r']) {
        return Err("Enter the table title on a single line.".into());
    }
    let mut characters = separator.chars();
    let delimiter = characters.next();
    if characters.next().is_some() {
        return Err("Enter a single field separator.".into());
    }
    let table = table_import::from_delimited(data, format, header, delimiter)?;
    Ok(if title.is_empty() {
        table
    } else {
        format!(".{title}\n{table}")
    })
}
#[component]
pub fn ImageLayoutFields(
    layout: RwSignal<ImageLayout>,
    source: RwSignal<String>,
    styles: RwSignal<Vec<crate::named_styles::NamedStyle>>,
    anchor: RwSignal<Option<String>>,
    changed: Callback<()>,
) -> impl IntoView {
    let proportion = layout.with_untracked(|layout| {
        let width: u32 = layout.width.parse().ok()?;
        let height: u32 = layout.height.parse().ok()?;
        (width > 0 && height > 0).then(|| f64::from(width) / f64::from(height))
    });
    let keep_proportion = RwSignal::new(proportion.is_some());
    view! {
        <details class="image-layout">
            <summary class="button">"Size, alignment, and caption"</summary>
            <div class="image-layout-fields">
                <label>"Width (px)" <input type="text" inputmode="numeric" placeholder="Original"
                    prop:value=move || layout.with(|layout| layout.width.clone())
                    on:input=move |event| {
                        let width = event_target_value(&event);
                        layout.update(|layout| {
                            if keep_proportion.get_untracked()
                                && let Some(proportion) = proportion
                                && let Ok(pixels) = width.parse::<u32>()
                                && pixels > 0
                            {
                                layout.height = (f64::from(pixels) / proportion).round().max(1.0).to_string();
                            }
                            layout.width = width;
                        });
                        changed.run(());
                    } />
                </label>
                <label>"Height (px)" <input type="text" inputmode="numeric" placeholder="Proportional"
                    prop:value=move || layout.with(|layout| layout.height.clone())
                    on:input=move |event| {
                        let height = event_target_value(&event);
                        layout.update(|layout| {
                            if keep_proportion.get_untracked()
                                && let Some(proportion) = proportion
                                && let Ok(pixels) = height.parse::<u32>()
                                && pixels > 0
                            {
                                layout.width = (f64::from(pixels) * proportion).round().max(1.0).to_string();
                            }
                            layout.height = height;
                        });
                        changed.run(());
                    } />
                </label>
                <Show when=move || proportion.is_some()>
                    <label class="table-option">
                        <input type="checkbox" prop:checked=keep_proportion
                            on:change=move |event| keep_proportion.set(event_target_checked(&event)) />
                        "Keep proportions"
                    </label>
                </Show>
                <FigurePrintWidth layout changed />
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || layout.with(|layout| layout.align_to_page)
                        on:change=move |event| {
                            layout.update(|layout| layout.align_to_page = event_target_checked(&event));
                            changed.run(());
                        } />
                    "Align PDF image to page edges"
                </label>
                <label>"Print fallback width" <input type="text" placeholder="e.g. 60%"
                    prop:value=move || layout.with(|layout| layout.scaled_width.clone())
                    on:input=move |event| { layout.update(|layout| layout.scaled_width = event_target_value(&event)); changed.run(()); } />
                </label>
                <label>"Intrinsic print scale (%)" <input type="text" inputmode="decimal" placeholder="Template default"
                    prop:value=move || layout.with(|layout| layout.print_scale.clone())
                    on:input=move |event| { layout.update(|layout| layout.print_scale = event_target_value(&event)); changed.run(()); } />
                </label>
                <label>"Alignment"
                    <select aria-label="Alignment" on:change=move |event| {
                        let value = event_target_value(&event);
                        if value != "inherited" {
                            layout.update(|layout| { layout.align = value; layout.align_inherited = false; });
                            changed.run(());
                        }
                    }>
                        {move || layout.with(|layout| layout.align_inherited.then(|| {
                            let label = match layout.align.as_str() {
                                "left" => "Left (document attribute)",
                                "center" => "Center (document attribute)",
                                _ => "Right (document attribute)",
                            };
                            view! { <option value="inherited" selected=true disabled=true>{label}</option> }
                        }))}
                        {[
                            ("", "Template default"), ("left", "Left"), ("center", "Center"), ("right", "Right")
                        ].into_iter().map(|(value, label)| view! {
                            <option value=value selected=move || layout.with(|layout| !layout.align_inherited && layout.align == value)>{label}</option>
                        }).collect_view()}
                    </select>
                </label>
                <label>"Text wrapping in HTML"
                    <select aria-label="Text wrapping in HTML" on:change=move |event| {
                        let value = event_target_value(&event);
                        if value != "inherited" {
                            layout.update(|layout| { layout.float = value; layout.float_inherited = false; });
                            changed.run(());
                        }
                    }>
                        {move || layout.with(|layout| layout.float_inherited.then(|| {
                            let label = if layout.float == "left" {
                                "Image on left (document attribute)"
                            } else {
                                "Image on right (document attribute)"
                            };
                            view! { <option value="inherited" selected=true disabled=true>{label}</option> }
                        }))}
                        {[
                            ("", "Template default"), ("left", "Image on left"), ("right", "Image on right")
                        ].into_iter().map(|(value, label)| view! {
                            <option value=value selected=move || layout.with(|layout| !layout.float_inherited && layout.float == value)>{label}</option>
                        }).collect_view()}
                    </select>
                </label>
                <label class="table-option">
                    <input type="checkbox" aria-label="Thumbnail frame in HTML"
                        prop:checked=move || layout.with(|layout| layout.thumbnail)
                        on:change=move |event| {
                            layout.update(|layout| {
                                layout.thumbnail = event_target_checked(&event);
                                layout.thumbnail_inherited = false;
                            });
                            changed.run(());
                        } />
                    "Thumbnail frame in HTML"
                    <Show when=move || layout.with(|layout| layout.thumbnail_inherited)>
                        " (document attribute)"
                    </Show>
                </label>
                <label class="table-option">
                    <input type="checkbox" aria-label="Hide template border in PDF"
                        prop:checked=move || layout.with(|layout| layout.hide_print_border)
                        on:change=move |event| {
                            layout.update(|layout| {
                                layout.hide_print_border = event_target_checked(&event);
                                layout.hide_print_border_inherited = false;
                            });
                            changed.run(());
                        } />
                    "Hide template border in PDF"
                    <Show when=move || layout.with(|layout| layout.hide_print_border_inherited)>
                        " (document attribute)"
                    </Show>
                </label>
                <TemplateImageFrame styles=styles
                    frame=Signal::derive(move || layout.with(|layout| layout.template_frame.clone()))
                    change=Callback::new(move |change| {
                        layout.update(|layout| layout.template_frame.change = change);
                        changed.run(());
                    }) />
                <Show when=move || layout.with(|layout| {
                    layout.has_shared_placement_roles || layout.template_frame.copies_shared_role()
                })>
                    <label class="table-option">
                        <input type="checkbox" aria-label="Use current styles on this image"
                            prop:checked=move || layout.with(|layout| layout.use_current_placement_roles)
                            on:change=move |event| {
                                layout.update(|layout| layout.use_current_placement_roles = event_target_checked(&event));
                                changed.run(());
                            } />
                        "Use current styles on this image"
                        <small>"Copies the remaining styles from their shared setting."</small>
                    </label>
                </Show>
                <label>"Caption" <input type="text"
                    prop:value=move || layout.with(|layout| layout.caption.clone())
                    on:input=move |event| { layout.update(|layout| layout.caption = event_target_value(&event)); changed.run(()); } />
                </label>
                <Show when=move || anchor.with(Option::is_some)>
                    <label>"Figure anchor" <input type="text" aria-label="Figure anchor"
                        prop:value=move || anchor.get().unwrap_or_default()
                        on:input=move |event| { anchor.set(Some(event_target_value(&event))); changed.run(()); } />
                    </label>
                </Show>
                <label class="table-option">
                    <input type="checkbox" aria-label="Custom caption prefix" prop:checked=move || layout.with(|layout| layout.caption_prefix.is_some())
                        on:change=move |event| {
                            layout.update(|layout| {
                                layout.caption_prefix = event_target_checked(&event).then(String::new);
                                layout.caption_sequence = None;
                            });
                            changed.run(());
                        } />
                    "Custom caption prefix"
                </label>
                <Show when=move || layout.with(|layout| layout.caption_prefix.is_some())>
                    <label>"Caption prefix" <input type="text" placeholder="Blank hides the prefix"
                        prop:value=move || layout.with(|layout| layout.caption_prefix.clone().unwrap_or_default())
                        on:input=move |event| { layout.update(|layout| layout.caption_prefix = Some(event_target_value(&event))); changed.run(()); } />
                    </label>
                    <FigureSequenceFields layout source changed />
                </Show>
                <label class="table-option">
                    <input type="checkbox" aria-label="Decorative image" prop:checked=move || layout.with(|layout| layout.decorative)
                        on:change=move |event| { layout.update(|layout| layout.decorative = event_target_checked(&event)); changed.run(()); } />
                    "Decorative image"
                </label>
                <label>"Image link" <input type="text"
                    prop:value=move || layout.with(|layout| layout.link.clone())
                    on:input=move |event| { layout.update(|layout| layout.link = event_target_value(&event)); changed.run(()); } />
                </label>
                <Show when=move || layout.with(|layout| !layout.link.is_empty())>
                    <label class="table-option">
                        <input type="checkbox" aria-label="Open image link in a new tab" prop:checked=move || layout.with(|layout| layout.window == "_blank")
                            on:change=move |event| { layout.update(|layout| layout.window = if event_target_checked(&event) { "_blank".into() } else { String::new() }); changed.run(()); } />
                        "Open image link in a new tab"
                    </label>
                </Show>
            </div>
        </details>
    }
}

#[component]
fn FigureSequenceFields(
    layout: RwSignal<ImageLayout>,
    source: RwSignal<String>,
    changed: Callback<()>,
) -> impl IntoView {
    use crate::source::CaptionSequence;
    view! {
        <label class="table-option">
            <input type="checkbox" aria-label="Number this caption"
                prop:checked=move || layout.with(|layout| layout.caption_sequence.is_some())
                on:change=move |event| {
                    layout.update(|layout| {
                        layout.caption_sequence = event_target_checked(&event).then(|| CaptionSequence {
                            name: "illustration".into(), start: String::new(), suffix: ". ".into(),
                        });
                    });
                    changed.run(());
                } />
            "Number this caption"
        </label>
        <Show when=move || layout.with(|layout| layout.caption_sequence.is_some())>
            <label>
                "Caption sequence"
                <input type="text" list="caption-sequences" aria-label="Caption sequence"
                    prop:value=move || layout.with(|layout| layout.caption_sequence.as_ref().map(|value| value.name.clone()).unwrap_or_default())
                    on:input=move |event| {
                        layout.update(|layout| if let Some(value) = &mut layout.caption_sequence {
                            value.name = event_target_value(&event);
                        });
                        changed.run(());
                    } />
                <datalist id="caption-sequences">
                    {source.with_untracked(|text| CaptionSequence::choices(text)).into_iter()
                        .map(|name| view! { <option value=name /> }).collect_view()}
                </datalist>
                <small>"Use the same name to number figures together."</small>
            </label>
            <label>
                "Starting number or letter"
                <input type="text" placeholder="Continue numbering" aria-label="Starting number or letter"
                    prop:value=move || layout.with(|layout| layout.caption_sequence.as_ref().map(|value| value.start.clone()).unwrap_or_default())
                    on:input=move |event| {
                        layout.update(|layout| if let Some(value) = &mut layout.caption_sequence {
                            value.start = event_target_value(&event);
                        });
                        changed.run(());
                    } />
            </label>
            <label>
                "After the number"
                <input type="text" aria-label="After the number"
                    prop:value=move || layout.with(|layout| layout.caption_sequence.as_ref().map(|value| value.suffix.clone()).unwrap_or_default())
                    on:input=move |event| {
                        layout.update(|layout| if let Some(value) = &mut layout.caption_sequence {
                            value.suffix = event_target_value(&event);
                        });
                        changed.run(());
                    } />
            </label>
        </Show>
    }
}

#[component]
fn FigurePrintWidth(layout: RwSignal<ImageLayout>, changed: Callback<()>) -> impl IntoView {
    let known = |unit: &str| PDF_WIDTH_UNITS.iter().any(|(value, _)| *value == unit);
    let unit = RwSignal::new(
        layout.with_untracked(|image| split_print_width(&image.pdf_width).1.to_owned()),
    );
    view! {
        <label>"PDF width" <input type="text" inputmode="decimal" placeholder="Template default"
            prop:value=move || layout.with(|image| {
                let (amount, suffix) = split_print_width(&image.pdf_width);
                if known(suffix) { amount.to_owned() } else { image.pdf_width.clone() }
            })
            on:input=move |event| {
                let value = event_target_value(&event);
                let value = value.trim();
                let (amount, suffix) = split_print_width(value);
                let authored = if !suffix.is_empty() {
                    if !amount.is_empty() && known(suffix) { unit.set(suffix.into()); }
                    value.to_owned()
                } else if amount.is_empty() {
                    String::new()
                } else {
                    format!("{amount}{}", unit.get_untracked())
                };
                layout.update(|image| image.pdf_width = authored);
                changed.run(());
            } />
        </label>
        <label>"PDF width unit"
            <select aria-label="PDF width unit" on:change=move |event| {
                let choice = event_target_value(&event);
                unit.set(choice.clone());
                layout.update(|image| {
                    let (amount, _) = split_print_width(&image.pdf_width);
                    if !amount.is_empty() { image.pdf_width = format!("{amount}{choice}"); }
                });
                changed.run(());
            }>
                {PDF_WIDTH_UNITS.iter().map(|&(value, label)| view! {
                    <option value=value selected=move || unit.with(|unit| unit == value)>{label}</option>
                }).collect_view()}
                {move || {
                    let current = unit.get();
                    (!known(&current)).then(|| {
                        let label = current.clone();
                        view! { <option value=current selected=true>{label}</option> }
                    })
                }}
            </select>
        </label>
    }
}

#[component]
pub fn CalloutsPanel(
    items: Vec<CalloutItem>,
    code_line: usize,
    source_line: usize,
    repair_lines: Vec<String>,
    insert_image: Callback<u32>,
    apply: Callback<callout_edit::Action, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    if items.iter().any(|item| item.missing_explanation || item.lines.is_empty()) {
        return view! {
            <RepairCalloutsPanel items code_line source_line repair_lines apply cancel />
        }.into_any();
    }
    let items = StoredValue::new(items);
    let selected = RwSignal::new(None::<u32>);
    let attaching = RwSignal::new(None::<u32>);
    let explanation = RwSignal::new(String::new());
    let changed = move || !items.with_value(|items| items.iter().any(|item| {
        selected.get() == Some(item.number) && explanation.with(|value| *value == item.explanation)
    }));
    let error = RwSignal::new(None::<String>);
    let commit = move |action| match apply.run(action) {
        Ok(()) => cancel.run(()),
        Err(message) => error.set(Some(message)),
    };
    view! {
        <form class="panel authoring-panel" aria-label="Code callouts"
            style:display=move || if attaching.with(Option::is_some) { "none" } else { "" }
            on:submit=move |event| {
                event.prevent_default();
                let explanation = explanation.get_untracked();
                commit(match selected.get_untracked() {
                    Some(number) => callout_edit::Action::Edit { number, explanation },
                    None => callout_edit::Action::Add { explanation },
                });
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Callout"
                <select aria-label="Callout" on:change=move |event| {
                    let number = event_target_value(&event).parse::<u32>().ok();
                    selected.set(number);
                    explanation.set(items.with_value(|items| items.iter()
                        .find(|item| Some(item.number) == number)
                        .map(|item| item.explanation.clone()).unwrap_or_default()));
                    error.set(None);
                }>
                    <option value="">{format!("New callout on code line {code_line}")}</option>
                    {items.with_value(|items| items.iter().map(|item| view! {
                        <option value=item.number.to_string()>{format!("{}. {}", item.number, item.explanation)}</option>
                    }).collect_view())}
                </select>
            </label>
            <label class="authoring-body">"Explanation"
                <textarea rows="3" prop:value=explanation
                    on:input=move |event| explanation.set(event_target_value(&event))></textarea>
            </label>
            <div class="authoring-actions">
                <button class="button" type="submit" prop:disabled=move || explanation.with(|text| text.trim().is_empty())>
                    {move || if selected.with(Option::is_some) { "Save explanation" } else { "Add callout" }}
                </button>
                <Show when=move || selected.with(Option::is_some)>
                    <button class="button" type="button"
                        title="Save any changes to the explanation before adding a block"
                        disabled=changed
                        on:click=move |_| attaching.set(selected.get_untracked())
                    >"Insert in explanation…"</button>
                    <button class="button" type="button"
                        title="Save any changes to the explanation before adding an image"
                        disabled=changed
                        on:click=move |_| {
                            if let Some(number) = selected.get_untracked() {
                                insert_image.run(number);
                            }
                        }
                    >"Insert image in explanation…"</button>
                    <button class="button" type="button" disabled=move || selected.get() == Some(1)
                        on:click=move |_| {
                            if let Some(number) = selected.get_untracked() {
                                commit(callout_edit::Action::Move { number, direction: Direction::Earlier });
                            }
                        }>"Move earlier"</button>
                    <button class="button" type="button"
                        disabled=move || selected.get() == items.with_value(|items| items.last().map(|item| item.number))
                        on:click=move |_| {
                            if let Some(number) = selected.get_untracked() {
                                commit(callout_edit::Action::Move { number, direction: Direction::Later });
                            }
                        }>"Move later"</button>
                    <Show when=move || items.with_value(|items| items.iter().any(|item| {
                        selected.get() == Some(item.number)
                            && item.lines.len() == 1
                            && item.lines[0] != source_line
                    }))>
                        <button class="button" type="button" on:click=move |_| {
                            if let Some(number) = selected.get_untracked() {
                                commit(callout_edit::Action::Relocate { number });
                            }
                        }>"Move marker to this line"</button>
                    </Show>
                    <Show when=move || items.with_value(|items| items.iter().any(|item| {
                        selected.get() == Some(item.number) && !item.lines.contains(&source_line)
                    }))>
                        <button class="button" type="button" on:click=move |_| {
                            if let Some(number) = selected.get_untracked() {
                                commit(callout_edit::Action::Repeat { number });
                            }
                        }>"Also mark this line"</button>
                    </Show>
                    <Show when=move || items.with_value(|items| items.iter().any(|item| {
                        selected.get() == Some(item.number)
                            && item.lines.len() > 1
                            && item.lines.contains(&source_line)
                    }))>
                        <button class="button" type="button" on:click=move |_| {
                            if let Some(number) = selected.get_untracked() {
                                commit(callout_edit::Action::UnmarkLine { number });
                            }
                        }>"Remove marker from this line"</button>
                    </Show>
                    <button class="button danger" type="button" on:click=move |_| {
                        if let Some(number) = selected.get_untracked() {
                            commit(callout_edit::Action::Remove { number });
                        }
                    }>"Remove callout"</button>
                </Show>
                <button class="button" type="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            </div>
            {move || error.get().map(|error| view! { <p class="authoring-error" role="alert">{error}</p> })}
        </form>
        {move || attaching.get().map(|number| view! {
            <InsertBlockPanel position=format!("In the explanation for callout {number}")
                managed=true native_compound=false
                insert=Callback::new(move |block| apply.run(callout_edit::Action::Attach { number, block }))
                cancel />
        })}
    }.into_any()
}

#[component]
fn RepairCalloutsPanel(
    items: Vec<CalloutItem>,
    code_line: usize,
    source_line: usize,
    repair_lines: Vec<String>,
    apply: Callback<callout_edit::Action, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let offset = source_line - code_line;
    let mut explanations = Vec::new();
    let mut markers = Vec::new();
    let mut fields = Vec::new();
    for item in items {
        let number = item.number;
        if item.missing_explanation {
            let text = RwSignal::new(String::new());
            explanations.push((number, text));
            let lines = item.lines.iter()
                .map(|line| (line - offset).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let label = format!("Explanation for callout {number}");
            fields.push(view! {
                <label class="authoring-body">
                    {label.clone()}
                    <small>{format!("Marked on code line {lines}")}</small>
                    <textarea aria-label=label rows="2" data-panel-focus="" required
                        on:input=move |event| text.set(event_target_value(&event))></textarea>
                </label>
            }.into_any());
        } else if item.lines.is_empty() {
            let line = RwSignal::new(source_line);
            markers.push((number, line));
            let label = format!("Code line for callout {number}");
            fields.push(view! {
                <label>
                    {label.clone()}
                    <small>{item.explanation}</small>
                    <select aria-label=label data-panel-focus=""
                        on:change=move |event| {
                            if let Ok(number) = event_target_value(&event).parse::<usize>() {
                                line.set(number + offset);
                            }
                        }>
                        {repair_lines.iter().enumerate().map(|(index, text)| {
                            let number = index + 1;
                            view! {
                                <option value=number.to_string() selected=number == code_line>
                                    {format!("{number} — {text}")}
                                </option>
                            }
                        }).collect_view()}
                    </select>
                </label>
            }.into_any());
        }
    }
    let error = RwSignal::new(None::<String>);
    view! {
        <form class="panel authoring-panel" aria-label="Repair code callouts" node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                let action = callout_edit::Action::Repair {
                    explanations: explanations.iter().map(|(n, text)| (*n, text.get_untracked())).collect(),
                    markers: markers.iter().map(|(n, line)| (*n, line.get_untracked())).collect(),
                };
                match apply.run(action) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <p>"Complete the missing markers or explanations. Existing pairs stay in place."</p>
            {fields}
            <button type="submit" class="button">"Repair callouts"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn DocumentFormattingFields(
    formatting: RwSignal<DocumentFormatting>,
    show_contents: RwSignal<bool>,
    book: Signal<bool>,
) -> impl IntoView {
    view! {
        <details class="document-layout">
            <summary class="button">"Contents, numbering, and page layout"</summary>
            <div class="document-layout-fields">
                <Show when=move || show_contents.get()>
                    <label>"Contents title" <input type="text" placeholder="Template default"
                        prop:value=move || formatting.with(|settings| settings.toc_title.clone())
                        on:input=move |event| formatting.update(|settings| settings.toc_title = event_target_value(&event)) />
                    </label>
                    <label>"Contents depth" <input type="number" min="1" max="5" placeholder="Default"
                        prop:value=move || formatting.with(|settings| settings.toc_depth.clone())
                        on:input=move |event| formatting.update(|settings| settings.toc_depth = event_target_value(&event)) />
                    </label>
                    <label>"Contents placement"
                        <select aria-label="Contents placement" on:change=move |event| formatting.update(|settings| settings.toc_position = event_target_value(&event))>
                            {[
                                ("", "After the document header"), ("preamble", "After the introduction"),
                                ("left", "Left sidebar in HTML"), ("right", "Right sidebar in HTML"),
                                ("macro", "At the contents block"),
                            ].into_iter().map(|(value, label)| view! {
                                <option value=value selected=move || formatting.with(|settings| {
                                    settings.toc_position == value || (value.is_empty() && settings.toc_position == "auto")
                                })>{label}</option>
                            }).collect_view()}
                        </select>
                    </label>
                </Show>
                <label class="document-checkbox">
                    <input type="checkbox" prop:checked=move || formatting.with(|settings| settings.numbered)
                        on:change=move |event| formatting.update(|settings| settings.numbered = event_target_checked(&event)) />
                    "Number sections"
                </label>
                <Show when=move || formatting.with(|settings| settings.numbered)>
                    <label class="document-checkbox">
                        <input type="checkbox" prop:checked=move || formatting.with(|settings| settings.number_special)
                            on:change=move |event| formatting.update(|settings| settings.number_special = event_target_checked(&event)) />
                        "Include special sections in numbering"
                    </label>
                    <label>"Numbering depth" <input type="number" min="1" max="5" placeholder="Default"
                        prop:value=move || formatting.with(|settings| settings.number_depth.clone())
                        on:input=move |event| formatting.update(|settings| settings.number_depth = event_target_value(&event)) />
                    </label>
                </Show>
                <Show when=move || book.get()>
                    <label class="document-checkbox">
                        <input type="checkbox" prop:checked=move || formatting.with(|settings| settings.number_parts)
                            on:change=move |event| formatting.update(|settings| settings.number_parts = event_target_checked(&event)) />
                        "Number book parts"
                    </label>
                    <label>"Book part label" <input type="text" placeholder="Part"
                        disabled=move || formatting.with(|settings| settings.hide_part_label)
                        prop:value=move || formatting.with(|settings| settings.part_label.clone())
                        on:input=move |event| formatting.update(|settings| settings.part_label = event_target_value(&event)) />
                    </label>
                    <label class="document-checkbox">
                        <input type="checkbox" prop:checked=move || formatting.with(|settings| settings.hide_part_label)
                            on:change=move |event| formatting.update(|settings| settings.hide_part_label = event_target_checked(&event)) />
                        "Hide book part label"
                    </label>
                    <label>"Chapter label" <input type="text" placeholder="Chapter"
                        disabled=move || formatting.with(|settings| settings.hide_chapter_label)
                        prop:value=move || formatting.with(|settings| settings.chapter_label.clone())
                        on:input=move |event| formatting.update(|settings| settings.chapter_label = event_target_value(&event)) />
                    </label>
                    <label class="document-checkbox">
                        <input type="checkbox" prop:checked=move || formatting.with(|settings| settings.hide_chapter_label)
                            on:change=move |event| formatting.update(|settings| settings.hide_chapter_label = event_target_checked(&event)) />
                        "Hide chapter label"
                    </label>
                </Show>
                <label>"Appendix label" <input type="text" placeholder="Appendix"
                    prop:value=move || formatting.with(|settings| settings.appendix_label.clone())
                    on:input=move |event| formatting.update(|settings| settings.appendix_label = event_target_value(&event)) />
                </label>
                <label>"Document language" <input type="text" placeholder="e.g. en or sv"
                    prop:value=move || formatting.with(|settings| settings.language.clone())
                    on:input=move |event| formatting.update(|settings| settings.language = event_target_value(&event)) />
                </label>
                <PaperSizeFields formatting />
                <label>"PDF orientation"
                    <select aria-label="PDF orientation" on:change=move |event| formatting.update(|settings| settings.orientation = event_target_value(&event))>
                        {[
                            ("", "Template default"), ("portrait", "Portrait"), ("landscape", "Landscape"),
                        ].into_iter().map(|(value, label)| view! {
                            <option value=value selected=move || formatting.with(|settings| settings.orientation == value)>{label}</option>
                        }).collect_view()}
                    </select>
                </label>
            </div>
        </details>
        <details class="document-layout">
            <summary class="button">"Code formatting"</summary>
            <div class="document-layout-fields">
                <label>"Syntax highlighter"
                    <select aria-label="Syntax highlighter"
                        on:change=move |event| formatting.update(|settings| settings.source_highlighter = event_target_value(&event))>
                        {[
                            ("", "Publisher default"), ("rouge", "Rouge"),
                            ("coderay", "CodeRay"), ("pygments", "Pygments"),
                            ("highlight.js", "Highlight.js (HTML)"),
                        ].into_iter().map(|(value, label)| view! {
                            <option value=value selected=move || formatting.with(|settings| settings.source_highlighter == value)>{label}</option>
                        }).collect_view()}
                        {move || formatting.with(|settings| {
                            let name = settings.source_highlighter.as_str();
                            (!matches!(name, "" | "rouge" | "coderay" | "pygments" | "highlight.js"))
                                .then(|| view! { <option value=name.to_owned() selected=true>{name.to_owned()}</option> })
                        })}
                    </select>
                </label>
                <label>"Default code language"
                    <input type="text" placeholder="Publisher default"
                        prop:value=move || formatting.with(|settings| settings.source_language.clone())
                        on:input=move |event| formatting.update(|settings| settings.source_language = event_target_value(&event)) />
                </label>
            </div>
        </details>
        <details class="document-layout">
            <summary class="button">"Table defaults"</summary>
            <div class="document-layout-fields">
                {TableDefault::ALL.into_iter().map(|field| view! {
                    <label>{field.label()}
                        <select aria-label=field.label() on:change=move |event| {
                            formatting.update(|state| state.set_table_default(field, event_target_value(&event)));
                        }>
                            <option value="" selected=move || formatting.with(|state| state.table_default(field).is_none())>"Document default"</option>
                            {move || formatting.with(|state| state.table_default(field).filter(|value| {
                                !field.choices().iter().any(|&(option, _)| option == *value)
                            }).map(|_| view! { <option value="saved" selected=true>"Use saved setting"</option> }))}
                            {field.choices().iter().map(|&(value, label)| view! {
                                <option value=value selected=move || formatting.with(|state| state.table_default(field) == Some(value))>{label}</option>
                            }).collect_view()}
                        </select>
                    </label>
                }).collect_view()}
            </div>
        </details>
    }
}

#[component]
fn PaperSizeFields(formatting: RwSignal<DocumentFormatting>) -> impl IntoView {
    let custom = move || formatting.with(|state| paper_dimensions(&state.paper_size).is_some());
    view! {
        <label class="document-checkbox">
            <input type="checkbox" prop:checked=custom on:change=move |event| {
                let checked = event_target_checked(&event);
                formatting.update(|state| state.paper_size = if checked { "[, ]".into() } else { String::new() });
            } />
            "Custom paper size"
        </label>
        <Show when=move || !custom()>
            <label>"PDF paper size"
                <input type="text" placeholder="Template default" list="document-paper-sizes"
                    prop:value=move || formatting.with(|state| state.paper_size.clone())
                    on:input=move |event| formatting.update(|state| state.paper_size = event_target_value(&event)) />
                <datalist id="document-paper-sizes">
                    { PAPER_SIZES.iter().copied().map(|size| view! { <option value=size /> }).collect_view() }
                </datalist>
            </label>
        </Show>
        <Show when=custom>
            <label>"Paper width"
                <input type="text" placeholder="e.g. 6in"
                    prop:value=move || formatting.with(|state| paper_dimensions(&state.paper_size).map_or(String::new(), |(width, _)| width.into()))
                    on:input=move |event| formatting.update(|state| {
                        let height = paper_dimensions(&state.paper_size).map_or("", |(_, height)| height);
                        state.paper_size = format!("[{}, {height}]", event_target_value(&event).trim());
                    }) />
            </label>
            <label>"Paper height"
                <input type="text" placeholder="e.g. 152mm"
                    prop:value=move || formatting.with(|state| paper_dimensions(&state.paper_size).map_or(String::new(), |(_, height)| height.into()))
                    on:input=move |event| formatting.update(|state| {
                        let width = paper_dimensions(&state.paper_size).map_or("", |(width, _)| width);
                        state.paper_size = format!("[{width}, {}]", event_target_value(&event).trim());
                    }) />
            </label>
        </Show>
    }
}

#[component]
pub fn DescriptionTermPanel(
    initial: String,
    apply: Callback<String, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let term = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    view! {
        <form class="panel image-panel" aria-label="Description term" node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(term.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Term"
                <input type="text" data-panel-focus="" prop:value=term
                    on:input=move |event| term.set(event_target_value(&event)) />
            </label>
            <button type="submit" class="button" disabled=move || term.with(|term| term.trim().is_empty())>"Apply term"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn InsertDescriptionEntryPanel(
    alternate_term: bool,
    apply: Callback<(String, String), Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let term = RwSignal::new(String::new());
    let definition = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let action = if alternate_term {
        "Add alternate term"
    } else {
        "Insert entry"
    };
    view! {
        <form class="panel image-panel" aria-label=if alternate_term { action } else { "Insert description entry" } node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                if let Err(message) = apply.run((term.get_untracked(), definition.get_untracked())) {
                    error.set(Some(message));
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Term"
                <input type="text" data-panel-focus="" prop:value=term
                    on:input=move |event| term.set(event_target_value(&event)) />
            </label>
            {(!alternate_term).then(|| view! {
                <label>"Definition"
                    <input type="text" prop:value=definition
                        on:input=move |event| definition.set(event_target_value(&event)) />
                </label>
            })}
            <button type="submit" class="button" disabled=move ||
                term.with(|value| value.trim().is_empty())
                    || !alternate_term && definition.with(|value| value.trim().is_empty())
            >{action}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn DescriptionLayoutPanel(
    initial: DescriptionSettings,
    apply: Callback<DescriptionSettings, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let layout = RwSignal::new(initial.layout);
    let stacked = RwSignal::new(initial.stacked);
    let custom_stop = RwSignal::new(initial.subject_stop.is_some());
    let subject_stop = RwSignal::new(initial.subject_stop.clone().unwrap_or_default());
    let term_width = RwSignal::new(initial.term_width.clone());
    let definition_width = RwSignal::new(initial.definition_width.clone());
    let bold_terms = RwSignal::new(initial.bold_terms);
    let initial_layout = initial.layout;
    let error = RwSignal::new(None::<String>);
    let choices = [
        (
            "vertical",
            "Terms above definitions",
            DescriptionLayout::Vertical,
        ),
        (
            "horizontal",
            "Terms beside definitions",
            DescriptionLayout::Horizontal,
        ),
        (
            "qanda",
            "Questions and answers",
            DescriptionLayout::QuestionAndAnswer,
        ),
        ("ordered", "Numbered terms", DescriptionLayout::Numbered),
        ("unordered", "Bulleted terms", DescriptionLayout::Bulleted),
    ];
    view! {
        <form class="panel image-panel" aria-label="Description list layout"
            on:submit=move |event| {
                event.prevent_default();
                let layout = layout.get_untracked();
                let mut settings = DescriptionSettings { layout, ..initial.clone() };
                if layout.has_markers() {
                    settings.stacked = stacked.get_untracked();
                    settings.subject_stop = custom_stop.get_untracked().then(|| subject_stop.get_untracked());
                }
                if layout == DescriptionLayout::Horizontal {
                    settings.term_width = term_width.get_untracked().trim().to_owned();
                    settings.definition_width = definition_width.get_untracked().trim().to_owned();
                    settings.bold_terms = bold_terms.get_untracked();
                }
                match apply.run(settings) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Layout"
                <select aria-label="Layout" on:change=move |event| {
                    let value = event_target_value(&event);
                    if let Some((_, _, selected)) = choices.into_iter().find(|(key, _, _)| *key == value) {
                        layout.set(selected);
                    }
                }>
                    {choices.into_iter().map(|(key, label, value)| view! {
                        <option value=key selected=value == initial_layout>{label}</option>
                    }).collect_view()}
                </select>
            </label>
            <Show when=move || layout.get() == DescriptionLayout::Horizontal>
                <label>"Term column width (%)"
                    <input type="text" inputmode="decimal" placeholder="Automatic"
                        aria-describedby="description-list-widths" prop:value=term_width
                        on:input=move |event| term_width.set(event_target_value(&event)) />
                </label>
                <label>"Definition column width (%)"
                    <input type="text" inputmode="decimal" placeholder="Automatic"
                        aria-describedby="description-list-widths" prop:value=definition_width
                        on:input=move |event| definition_width.set(event_target_value(&event)) />
                </label>
                <label class="table-option">
                    <input type="checkbox" aria-describedby="description-list-widths"
                        prop:checked=bold_terms
                        on:change=move |event| bold_terms.set(event_target_checked(&event)) />
                    "Bold terms"
                </label>
                <small id="description-list-widths">"These settings apply to the canvas and HTML. The current PDF publisher sizes horizontal lists automatically and uses the template’s term weight."</small>
            </Show>
            <Show when=move || layout.get().has_markers()>
                <label class="table-option">
                    <input type="checkbox" prop:checked=stacked
                        on:change=move |event| stacked.set(event_target_checked(&event)) />
                    "Stack term above definition"
                </label>
                <label class="table-option">
                    <input type="checkbox" prop:checked=custom_stop
                        on:change=move |event| custom_stop.set(event_target_checked(&event)) />
                    "Use a custom separator"
                </label>
                <Show when=move || custom_stop.get()>
                    <label>"Separator after term"
                        <input type="text" prop:value=subject_stop
                            on:input=move |event| subject_stop.set(event_target_value(&event)) />
                    </label>
                </Show>
            </Show>
            <button type="submit" class="button">"Apply layout"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn StylePanel(
    form_label: &'static str,
    style_label: &'static str,
    apply_label: &'static str,
    initial: &'static str,
    choices: Vec<&'static str>,
    #[prop(optional_no_strip)] keep_with_next: Option<bool>,
    #[prop(optional_no_strip)] outline_depth: Option<String>,
    #[prop(optional_no_strip)] hide_in_pdf: Option<bool>,
    apply: Callback<(String, Option<bool>, Option<String>, Option<bool>), Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let current = RwSignal::new(initial.to_owned());
    let keep_with_next = RwSignal::new(keep_with_next);
    let initial_depth = StoredValue::new(outline_depth.clone());
    let outline_depth = RwSignal::new(outline_depth);
    let hide_in_pdf = RwSignal::new(hide_in_pdf);
    let error = RwSignal::new(None::<String>);
    view! {
        <form class="panel image-panel" aria-label=form_label node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                let style = current.get_untracked();
                let bookmark_depth = outline_depth.get_untracked().filter(|depth| {
                    style != "Discrete heading" && initial_depth.with_value(|initial| initial.as_ref() != Some(depth))
                });
                let hide_heading = hide_in_pdf.get_untracked().filter(|_| style != "Discrete heading");
                match apply.run((style, keep_with_next.get_untracked(), bookmark_depth, hide_heading)) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>{style_label}
                <select aria-label=style_label data-panel-focus=""
                    on:change=move |event| current.set(event_target_value(&event))>
                    {choices.into_iter().map(|style| view! {
                        <option value=style selected=style == initial>{style}</option>
                    }).collect_view()}
                </select>
            </label>
            <Show when=move || initial == "Quote" && current.with(|style| style != initial)>
                <small>"Any author and citation will remain as an editable final paragraph."</small>
            </Show>
            <Show when=move || keep_with_next.with(Option::is_some)>
                <label class="table-option">
                    <input type="checkbox"
                        prop:checked=move || keep_with_next.get() == Some(true)
                        on:change=move |event| keep_with_next.set(Some(event_target_checked(&event))) />
                    "Keep heading with next content in PDF"
                </label>
            </Show>
            <Show when=move || current.with(|style| style != "Discrete heading") && outline_depth.with(Option::is_some)>
                <label>"PDF bookmark depth"
                    <input type="text" inputmode="numeric" placeholder="Use document or parent setting"
                        aria-describedby="section-bookmark-depth-help"
                        prop:value=move || outline_depth.get().unwrap_or_default()
                        on:input=move |event| outline_depth.set(Some(event_target_value(&event))) />
                </label>
                <small id="section-bookmark-depth-help">"A depth of 0–5 applies to this branch. A depth below this heading’s level hides the branch."</small>
            </Show>
            <Show when=move || current.with(|style| style != "Discrete heading") && hide_in_pdf.with(Option::is_some)>
                <label class="table-option">
                    <input type="checkbox" aria-describedby="section-hide-heading-help"
                        prop:checked=move || hide_in_pdf.get() == Some(true)
                        on:change=move |event| hide_in_pdf.set(Some(event_target_checked(&event))) />
                    "Hide heading in PDF body"
                </label>
                <small id="section-hide-heading-help">"The heading remains available in Rich text and serves as a link target."</small>
            </Show>
            <button type="submit" class="button">{apply_label}</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}
#[component]
pub fn TablePropertiesPanel(
    properties: RwSignal<TableProperties>,
    apply: Callback<TableProperties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let error = RwSignal::new(None::<String>);
    let columns = properties.with_untracked(|props| props.columns.as_ref().map(Vec::len));
    view! {
        <form class="panel image-panel" aria-label="Table properties" node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(properties.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Caption" <input type="text" data-panel-focus=""
                prop:value=move || properties.with(|settings| settings.caption.clone())
                on:input=move |event| properties.update(|settings| settings.caption = event_target_value(&event)) />
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || properties.with(|settings| settings.header)
                    on:change=move |event| properties.update(|settings| settings.header = event_target_checked(&event)) />
                "Header row"
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || properties.with(|settings| settings.footer)
                    on:change=move |event| properties.update(|settings| settings.footer = event_target_checked(&event)) />
                "Footer row"
            </label>
            <label>"Row shading"
                <select aria-label="Row shading" on:change=move |event| properties.update(|settings| settings.stripes = event_target_value(&event))>
                    {[
                        ("", "Template default"), ("none", "None"), ("all", "Every row"),
                        ("even", "Even rows"), ("odd", "Odd rows"), ("hover", "On hover in HTML"),
                    ].into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || properties.with(|settings| settings.stripes == value)>{label}</option>
                    }).collect_view()}
                </select>
            </label>
            <button type="submit" class="button">"Apply table properties"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            <details class="document-layout">
                <summary>"Table layout"</summary>
                <div class="document-layout-fields">
                    <TableChoice label="Frame" properties read=|props| &props.frame write=|props, value| props.frame = value
                        choices=&[("", "Template default"), ("all", "All edges"), ("ends", "Top and bottom"), ("sides", "Sides"), ("none", "None")] />
                    <TableChoice label="Grid" properties read=|props| &props.grid write=|props, value| props.grid = value
                        choices=&[("", "Template default"), ("all", "Rows and columns"), ("rows", "Rows"), ("cols", "Columns"), ("none", "None")] />
                    <TableChoice label="Table alignment" properties read=|props| &props.position write=|props, value| props.position = value
                        choices=&[("", "Template default"), ("left", "Left"), ("center", "Center"), ("right", "Right"), ("float-left", "Wrap text on the right"), ("float-right", "Wrap text on the left")] />
                    <label>"Pagination in PDF"
                        <select aria-label="Pagination in PDF"
                            on:change=move |event| properties.update(|props| props.pagination = event_target_value(&event))>
                            {[
                                ("", "Publisher default"),
                                ("unbreakable", "Keep table together"),
                                ("breakable", "Keep caption with first row"),
                            ].into_iter().map(|(value, title)| view! {
                                <option value=value selected=move || properties.with(|props| props.pagination == value)>{title}</option>
                            }).collect_view()}
                            <Show when=move || properties.with(|props| props.pagination == "conflicting")>
                                <option value="conflicting" selected=true disabled=true>"Conflicting options in this table"</option>
                            </Show>
                        </select>
                        <Show when=move || properties.with(|props| props.pagination == "unbreakable")>
                            <small>"Tables taller than a page can still split."</small>
                        </Show>
                        <Show when=move || properties.with(|props| props.pagination == "breakable")>
                            <small>"Applies to captions above the table."</small>
                        </Show>
                    </label>
                    <label>"Table width (%)" <input type="number" min="1" max="100"
                        prop:value=move || properties.with(|props| props.width.map(|width| width.to_string()).unwrap_or_default())
                        on:input=move |event| properties.update(|props| props.width = event_target_value(&event).parse().ok()) />
                    </label>
                    <label class="table-option">
                        <input type="checkbox" prop:checked=move || properties.with(|props| props.autowidth)
                            on:change=move |event| properties.update(|props| props.autowidth = event_target_checked(&event)) />
                        "Fit table to content"
                    </label>
                    <label class="table-option">
                        <input type="checkbox" prop:checked=move || properties.with(|props| props.caption_prefix.is_some())
                            on:change=move |event| properties.update(|props| props.caption_prefix = event_target_checked(&event).then(String::new)) />
                        "Customize caption prefix"
                    </label>
                    <label>"Caption prefix" <input type="text" placeholder="Blank omits the prefix"
                        prop:disabled=move || properties.with(|props| props.caption_prefix.is_none())
                        prop:value=move || properties.with(|props| props.caption_prefix.clone().unwrap_or_default())
                        on:input=move |event| properties.update(|props| props.caption_prefix = Some(event_target_value(&event))) />
                    </label>
                </div>
            </details>
            {columns.map(|count| view! {
                <details class="document-layout">
                    <summary>"Column layout"</summary>
                    <div class="document-layout-fields">
                        {(0..count).map(|column| view! { <TableColumnFields properties column /> }).collect_view()}
                    </div>
                </details>
            })}
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn CellPropertiesPanel(
    initial: CellFormatting,
    apply: Callback<CellFormatting, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let style_editable = initial.style_editable;
    let settings = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    let choices = [
        (
            "Horizontal alignment",
            &[
                ("", "Column default"),
                ("left", "Left"),
                ("center", "Center"),
                ("right", "Right"),
            ][..],
            (|cell: &CellFormatting| &cell.horizontal) as fn(&CellFormatting) -> &String,
            (|cell: &mut CellFormatting, value| cell.horizontal = value)
                as fn(&mut CellFormatting, String),
            true,
        ),
        (
            "Vertical alignment",
            &[
                ("", "Column default"),
                ("top", "Top"),
                ("middle", "Middle"),
                ("bottom", "Bottom"),
            ][..],
            |cell| &cell.vertical,
            |cell, value| cell.vertical = value,
            true,
        ),
        (
            "Cell style",
            &[
                ("", "Column default"),
                ("default", "Body text"),
                ("asciidoc", "Rich content"),
                ("emphasis", "Emphasis"),
                ("header", "Header"),
                ("literal", "Literal"),
                ("monospace", "Monospace"),
                ("strong", "Strong"),
            ][..],
            |cell| &cell.style,
            |cell, value| cell.style = value,
            style_editable,
        ),
    ];
    view! {
        <form class="panel image-panel" aria-label="Cell properties"
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(settings.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            {choices.into_iter().map(|(label, options, read, write, enabled)| view! {
                <label>{label}
                    <select aria-label=label disabled=!enabled on:change=move |event| {
                        settings.update(|cell| write(cell, event_target_value(&event)));
                    }>
                        {options.iter().map(|&(value, title)| view! {
                            <option value=value selected=move || settings.with(|cell| read(cell) == value)>{title}</option>
                        }).collect_view()}
                    </select>
                </label>
            }).collect_view()}
            <button type="submit" class="button">"Apply cell properties"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
fn TableChoice(
    label: &'static str,
    properties: RwSignal<TableProperties>,
    choices: &'static [(&'static str, &'static str)],
    read: fn(&TableProperties) -> &String,
    write: fn(&mut TableProperties, String),
) -> impl IntoView {
    view! {
        <label>{label}
            <select aria-label=label on:change=move |event| properties.update(|props| write(props, event_target_value(&event)))>
                {choices.iter().map(|&(value, title)| view! {
                    <option value=value selected=move || properties.with(|props| read(props) == value)>{title}</option>
                }).collect_view()}
            </select>
        </label>
    }
}

#[component]
fn TableColumnFields(properties: RwSignal<TableProperties>, column: usize) -> impl IntoView {
    let update = move |edit: fn(&mut crate::table_edit::ColumnFormatting, String), value| {
        properties.update(|props| {
            if let Some(fields) = props
                .columns
                .as_mut()
                .and_then(|columns| columns.get_mut(column))
            {
                edit(fields, value);
            }
        });
    };
    let label = format!("Column {}", column + 1);
    let choices = [
        (
            "Horizontal alignment",
            &[("left", "Left"), ("center", "Center"), ("right", "Right")][..],
            (|c: &crate::table_edit::ColumnFormatting| &c.horizontal)
                as fn(&crate::table_edit::ColumnFormatting) -> &String,
            (|c: &mut crate::table_edit::ColumnFormatting, value| c.horizontal = value)
                as fn(&mut crate::table_edit::ColumnFormatting, String),
        ),
        (
            "Vertical alignment",
            &[("top", "Top"), ("middle", "Middle"), ("bottom", "Bottom")][..],
            |c| &c.vertical,
            |c, value| c.vertical = value,
        ),
        (
            "Cell style",
            &[
                ("default", "Default"),
                ("asciidoc", "Rich AsciiDoc"),
                ("emphasis", "Emphasis"),
                ("header", "Header"),
                ("literal", "Literal"),
                ("monospace", "Monospace"),
                ("strong", "Strong"),
            ][..],
            |c| &c.style,
            |c, value| c.style = value,
        ),
    ];
    view! {
        <fieldset>
            <legend>{label.clone()}</legend>
            <label>"Relative width"
                <input type="number" min="1" required aria-label=format!("{label} width")
                    prop:value=move || properties.with(|props| props.columns.as_ref().and_then(|cols| cols.get(column))
                        .map(|column| column.width.to_string()).unwrap_or_default())
                    on:input=move |event| update(|c, value| {
                        if let Ok(width) = value.parse() { c.width = width; }
                    }, event_target_value(&event)) />
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || properties.with(|props| props.columns.as_ref().and_then(|cols| cols.get(column)).is_some_and(|c| c.autowidth))
                    on:change=move |event| update(|c, value| c.autowidth = value == "true", event_target_checked(&event).to_string()) />
                "Fit to content"
            </label>
            {choices.into_iter().map(|(name, options, read, write)| view! {
                <label>{name}
                    <select aria-label=format!("{label} {name}") on:change=move |event| update(write, event_target_value(&event))>
                        {options.iter().map(|&(value, title)| view! {
                            <option value=value selected=move || properties.with(|props| props.columns.as_ref()
                                .and_then(|cols| cols.get(column)).is_some_and(|fields| read(fields) == value))>{title}</option>
                        }).collect_view()}
                    </select>
                </label>
            }).collect_view()}
        </fieldset>
    }
}

#[component]
pub(crate) fn ChecklistConversionPanel(
    ordered: bool,
    done: usize,
    total: usize,
    apply: Callback<bool, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let keep = RwSignal::new(true);
    let error = RwSignal::new(None::<String>);
    view! {
        <form class="panel authoring-panel" aria-label="Convert checklist" node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                if let Err(message) = apply.run(keep.get_untracked()) {
                    error.set(Some(message));
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <p>{format!("Completed at this level — {done} of {total}. Nested lists keep their checkboxes.")}</p>
            <label class="table-option">
                <input type="checkbox" data-panel-focus="" prop:checked=keep
                    on:change=move |event| {
                        keep.set(event_target_checked(&event));
                        error.set(None);
                    } />
                "Keep completion status as text"
            </label>
            <p>{move || if keep.get() {
                "“Done” and “To do” will replace the checkboxes."
            } else {
                "This removes the checkboxes and completion status at this level."
            }}</p>
            <button type="submit" class="button" class:danger=move || !keep.get()>
                {if ordered { "Convert to steps" } else { "Convert to bullets" }}
            </button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn ListPropertiesPanel(
    initial: ListProperties,
    apply: Callback<ListProperties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let ordered = initial.ordered;
    let properties = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);
    view! {
        <form class="panel image-panel" aria-label="List properties"
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(properties.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Marker style"
                <select aria-label="Marker style" on:change=move |event| properties.update(|props| props.style = event_target_value(&event))>
                    {(if ordered { ORDERED_STYLES } else { UNORDERED_STYLES }).iter().map(|&(value, label)| view! {
                        <option value=value selected=move || properties.with(|props| props.style == value)>{label}</option>
                    }).collect_view()}
                </select>
            </label>
            <Show when=move || ordered>
                <label>"Start at" <input type="text" inputmode="numeric" placeholder="Default"
                    prop:value=move || properties.with(|props| props.start.clone())
                    on:input=move |event| properties.update(|props| props.start = event_target_value(&event)) />
                </label>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || properties.with(|props| props.reversed)
                        on:change=move |event| properties.update(|props| props.reversed = event_target_checked(&event)) />
                    "Count down"
                </label>
            </Show>
            <Show when=move || !ordered>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || properties.with(|props| props.interactive)
                        on:change=move |event| properties.update(|props| props.interactive = event_target_checked(&event)) />
                    "Clickable checkboxes"
                </label>
            </Show>
            <button type="submit" class="button">"Apply list properties"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn InlinePropertiesPanel(
    initial: Option<InlineFields>,
    initial_image: InlineImageProperties,
    styles: RwSignal<Vec<crate::named_styles::NamedStyle>>,
    selected_text: String,
    source: RwSignal<String>,
    apply: Callback<(InlineFields, InlineImageProperties), Result<(), String>>,
    project_image_owner: Signal<Option<String>>,
    select_project_image: Callback<String, Result<String, String>>,
    figure_placement: Option<FigurePlacement>,
    move_to_figure: Callback<(InlineFields, InlineImageProperties, String), Result<(), String>>,
    delete_anchor: Callback<(), Result<(), String>>,
    delete_footnote: Callback<(), Result<(), String>>,
    edit_shared_footnote: Callback<(), Result<(), String>>,
    delete_image: Callback<(), Result<(), String>>,
    remove_index: Callback<(), Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let editing = initial.is_some();
    let editing_anchor = initial
        .as_ref()
        .is_some_and(|fields| fields.kind == InlineKind::Anchor);
    let editing_image = initial
        .as_ref()
        .is_some_and(|fields| fields.kind == InlineKind::Image);
    let editing_index = initial.as_ref().is_some_and(|fields| {
        matches!(
            fields.kind,
            InlineKind::IndexTerm | InlineKind::VisibleIndexTerm
        )
    });
    let formatted_index = initial.as_ref().is_some_and(|fields| {
        fields.kind == InlineKind::VisibleIndexTerm
            && !selected_text.is_empty()
            && selected_text != fields.primary
    });
    let index_display = StoredValue::new(selected_text.clone());
    let editing_footnote_reference = initial
        .as_ref()
        .is_some_and(|fields| fields.kind == InlineKind::FootnoteReference);
    let note_removal = initial.as_ref().and_then(|fields| match fields.kind {
        InlineKind::Footnote if fields.secondary.is_empty() => Some("Delete footnote"),
        InlineKind::Footnote => Some("Delete footnote and references"),
        InlineKind::FootnoteReference => Some("Delete this footnote reference"),
        _ => None,
    });
    let initial = initial.unwrap_or_else(|| InlineFields {
        kind: InlineKind::CrossReference,
        primary: String::new(),
        secondary: selected_text.clone(),
        tertiary: String::new(),
    });
    let fields = RwSignal::new(initial);
    let mut initial_image = initial_image;
    let inherited_description = RwSignal::new(initial_image.take_inherited_description());
    let image = RwSignal::new(initial_image);
    let heading = RwSignal::new(String::new());
    let primary_input = NodeRef::<html::Input>::new();
    let symbol_input = NodeRef::<html::Select>::new();
    let file_input = NodeRef::<html::Input>::new();
    let file_name = RwSignal::new(None::<String>);
    let file_revision = RwSignal::new(0_u64);
    let loading_file = RwSignal::new(false);
    let reset_file = move || {
        file_revision.update(|revision| *revision += 1);
        file_name.set(None);
        loading_file.set(false);
    };
    let kind = Memo::new(move |_| fields.with(|fields| fields.kind));
    let choices = Memo::new(move |_| {
        let kind = kind.get();
        let mut choices =
            source.with(|source| crate::inline_authoring::reference_choices(kind, source));
        choices.sort_by(|first, second| first.1.cmp(&second.1));
        choices
    });
    let error = RwSignal::new(None::<String>);
    let browse_project_image = NodeRef::<leptos::html::Button>::new();
    let browsing_images = RwSignal::new(false);
    Effect::new(move |_| {
        if kind.get() != InlineKind::Image {
            browsing_images.set(false);
        }
    });
    let close_image_chooser = move |()| {
        browsing_images.set(false);
        if let Some(button) = browse_project_image.get_untracked() {
            let _ = button.focus();
        }
    };
    Effect::new(move |_| {
        if let Some(input) = primary_input.get() {
            let _ = input.focus();
        } else if let Some(input) = symbol_input.get() {
            let _ = input.focus();
        }
    });
    view! {
        <form class="panel image-panel"
            aria-label=if editing { "Edit inline element" } else { "Insert inline element" }
            on:submit=move |event| {
                event.prevent_default();
                if loading_file.get_untracked() {
                    return;
                }
                match apply.run((fields.get_untracked(), image.get_untracked())) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>
                "Element type"
                <select aria-label="Element type" disabled=editing
                    on:change=move |event| {
                        let index = event_target_value(&event).parse::<usize>().ok();
                        if let Some(kind) = index.and_then(|index| InlineKind::ALL.get(index).copied()) {
                            reset_file();
                            let mut replacement = InlineFields {
                                kind, primary: String::new(), secondary: String::new(), tertiary: String::new(),
                            };
                            match kind {
                                InlineKind::CrossReference | InlineKind::Image => replacement.secondary = selected_text.clone(),
                                InlineKind::Anchor | InlineKind::FootnoteReference | InlineKind::AttributeReference | InlineKind::Symbol | InlineKind::SequenceCounter | InlineKind::AdvanceSequence => {}
                                _ => replacement.primary = selected_text.clone(),
                            }
                            fields.set(replacement);
                            error.set(None);
                        }
                    }
                >
                    {InlineKind::ALL.into_iter().enumerate().map(|(index, kind)| {
                        view! {
                            <option value=index.to_string() selected=move || fields.with(|fields| fields.kind == kind)>
                                {kind.label()}
                            </option>
                        }
                    }).collect_view()}
                </select>
            </label>
            <Show when=move || choices.with(|choices| !choices.is_empty())>
                <label>"Existing target"
                    <select aria-label="Existing target" on:change=move |event| {
                        let target = event_target_value(&event);
                        if !target.is_empty() {
                            fields.update(|fields| fields.primary = target);
                        }
                    }>
                        <option value="" selected=move || fields.with(|fields|
                            !choices.with(|choices| choices.iter().any(|(value, _)| value == &fields.primary))
                        )>"Choose a target"</option>
                        {move || choices.get().into_iter().map(|(value, label)| {
                            view! { <option value=value.clone()
                                selected=move || fields.with(|fields| fields.primary == value)>{label}</option> }
                        }).collect_view()}
                    </select>
                </label>
            </Show>
            <Show when=move || kind.get() != InlineKind::Symbol>
            <label class:equation-notation=move || kind.get()==InlineKind::Equation>
                {move || fields.with(|fields| fields.kind.primary_label())}
                <input type="text" node_ref=primary_input readonly=formatted_index
                    aria-label=move || fields.with(|fields| fields.kind.primary_label())
                    aria-describedby=formatted_index.then_some("inline-index-text-help")
                    prop:value=move || fields.with(|fields| {
                        if formatted_index {
                            index_display.get_value()
                        } else if fields.kind == InlineKind::Image && fields.primary.starts_with("data:image/") {
                            String::new()
                        } else {
                            fields.primary.clone()
                        }
                    })
                    on:input=move |event| {
                        if kind.get_untracked() == InlineKind::Image {
                            reset_file();
                        }
                        fields.update(|fields| fields.primary = event_target_value(&event));
                    } />
                {formatted_index.then(|| view! { <small id="inline-index-text-help">"Edit this formatted phrase directly in the document."</small> })}
            </label>
            </Show>
            <Show when=move || kind.get() == InlineKind::Image>
                <input type="file" node_ref=file_input accept="image/png,image/jpeg,image/svg+xml"
                    aria-label="Upload inline image" on:change=move |event| {
                        let input = event_target::<web_sys::HtmlInputElement>(&event);
                        let Some(file) = input.files().and_then(|files| files.item(0)) else { return };
                        input.set_value("");
                        file_revision.update(|revision| *revision += 1);
                        let revision = file_revision.get_untracked();
                        loading_file.set(true);
                        error.set(None);
                        spawn_local(async move {
                            let selected = crate::storage::load_image_file(file).await;
                            if file_revision.try_get_untracked() != Some(revision) {
                                return;
                            }
                            loading_file.set(false);
                            match selected {
                                Ok(file) => {
                                    fields.update(|fields| fields.primary = file.data);
                                    file_name.set(Some(file.name));
                                }
                                Err(message) => error.set(Some(message)),
                            }
                        });
                    } />
                <button type="button" class="button" disabled=loading_file
                    on:click=move |_| { if let Some(input) = file_input.get() { input.click(); } }>
                    "Choose image…"
                </button>
                {move || project_image_owner.get().map(|owner| view! {
                    <div class="project-image-chooser">
                        <button type="button" class="button" node_ref=browse_project_image
                            aria-expanded=move || if browsing_images.get() { "true" } else { "false" }
                            on:click=move |_| browsing_images.set(true)>
                            "Choose project image…"
                        </button>
                        <Show when=move || browsing_images.get()>
                            <crate::include_panel::ProjectFileChooser owner=owner.clone()
                                kind=crate::pdf_preview::ProjectFileKind::Image
                                choose=Callback::new(move |file| {
                                    close_image_chooser(());
                                    match select_project_image.run(file) {
                                        Ok(target) => {
                                            reset_file();
                                            fields.update(|field| field.primary = target);
                                            error.set(None);
                                        }
                                        Err(message) => error.set(Some(message)),
                                    }
                                })
                                cancel=Callback::new(close_image_chooser) />
                        </Show>
                    </div>
                })}
                <Show when=move || fields.with(|fields| fields.primary.starts_with("data:image/"))>
                    <small>{move || file_name.get().unwrap_or_else(|| "Embedded image".into())}</small>
                </Show>
            </Show>
            <Show when=move || kind.get() == InlineKind::Symbol>
                <label>"Character"
                    <select aria-label="Character" node_ref=symbol_input on:change=move |event| fields.update(|field| field.primary = event_target_value(&event))>
                        <option value="">"Choose a character"</option>
                        {crate::inline_authoring::SYMBOLS.iter().map(|&(id, label, _)| view! {
                            <option value=id selected=move || fields.with(|field| field.primary == id)>{label}</option>
                        }).collect_view()}
                    </select>
                </label>
            </Show>
            {move || fields.with(|fields| (fields.kind != InlineKind::Equation)
                .then(|| fields.kind.secondary_label()).flatten()).map(|label| view! {
                <label>{label}
                    <input type="text" aria-label=label
                        prop:value=move || inherited_description.get().unwrap_or_else(|| fields.with(|fields| fields.secondary.clone()))
                        on:input=move |event| {
                            inherited_description.set(None);
                            fields.update(|fields| fields.secondary = event_target_value(&event));
                        } />
                    <Show when=move || inherited_description.with(Option::is_some)>
                        <small>"From a document attribute"</small>
                    </Show>
                </label>
            })}
            <Show when=move || kind.get() == InlineKind::Equation>
                <label>"Notation"
                    <select aria-label="Notation" on:change=move |event| fields.update(|field| field.secondary = event_target_value(&event))>
                        <option value="" selected=move || fields.with(|field| field.secondary.is_empty())>"Document default"</option>
                        <option value="asciimath" selected=move || fields.with(|field| field.secondary == "asciimath")>"AsciiMath"</option>
                        <option value="latexmath" selected=move || fields.with(|field| field.secondary == "latexmath")>"LaTeX"</option>
                    </select>
                </label>
                <crate::equation_builder::EquationBuilder
                    notation=Memo::new(move |_| {
                        use crate::equation_edit::EquationNotation;
                        let latex = fields.with(|v| match v.secondary.as_str() {
                            "" => source.with_untracked(|text| crate::document_settings::read(text)
                                .attributes.get("stem").is_some_and(|s| matches!(s.as_str(),"latexmath"|"latex"|"tex"))),
                            "latexmath" | "latex" => true,
                            _ => false,
                        });
                        if latex {EquationNotation::LaTeX} else {EquationNotation::AsciiMath}
                    })
                    expression=Signal::derive(move || fields.with(|v| v.primary.clone()))
                    update=Callback::new(move |text| fields.update(|v| v.primary=text)) />
            </Show>
            <Show when=move || kind.get() == InlineKind::LiteralText>
                <label>"Text handling"
                    <select aria-label="Text handling"
                        on:change=move |event| fields.update(|field| field.secondary = event_target_value(&event))>
                        {crate::inline_authoring::LITERAL_TEXT_MODES.iter().map(|&(id, label)| view! {
                            <option value=id selected=move || fields.with(|field| field.secondary == id)>{label}</option>
                        }).collect_view()}
                    </select>
                </label>
            </Show>
            {move || fields.with(|fields| (fields.kind != InlineKind::Image)
                .then(|| fields.kind.tertiary_label()).flatten()).map(|label| view! {
                <label>{label} <input type="text"
                    prop:value=move || fields.with(|fields| fields.tertiary.clone())
                    on:input=move |event| fields.update(|fields| fields.tertiary = event_target_value(&event)) />
                </label>
            })}
            <Show when=move || kind.get() == InlineKind::Image>
                <InlineImageFields properties=image styles=styles />
            </Show>
            <button type="submit" class="button" disabled=move || loading_file.get() || formatted_index>
                {if editing { "Apply inline changes" } else { "Insert" }}
            </button>
            {figure_placement.map(|placement| view! {
                <Show when=move || placement.replacement_heading>
                    <label>"Replacement heading"
                        <input type="text" on:input=move |event| heading.set(event_target_value(&event)) />
                    </label>
                </Show>
                <button type="button" class="button" title=placement.label
                    disabled=move || loading_file.get() || placement.replacement_heading && heading.with(|value| value.trim().is_empty())
                    on:click=move |_| match move_to_figure.run((fields.get_untracked(), image.get_untracked(), heading.get_untracked())) {
                        Ok(()) => cancel.run(()),
                        Err(message) => error.set(Some(message)),
                    }>"Move to figure"</button>
            })}
            {editing_anchor.then(|| view! {
                <button type="button" class="button" on:click=move |_| {
                    if let Err(message) = delete_anchor.run(()) {
                        error.set(Some(message));
                    }
                }>"Delete anchor"</button>
            })}
            {note_removal.map(|label| view! {
                <button type="button" class="button" on:click=move |_| {
                    if let Err(message) = delete_footnote.run(()) {
                        error.set(Some(message));
                    }
                }>{label}</button>
            })}
            {editing_footnote_reference.then(|| view! {
                <button type="button" class="button" on:click=move |_| {
                    if let Err(message) = edit_shared_footnote.run(()) {
                        error.set(Some(message));
                    }
                }>"Edit shared footnote text"</button>
            })}
            {editing_image.then(|| view! {
                <button type="button" class="button" on:click=move |_| {
                    if let Err(message) = delete_image.run(()) {
                        error.set(Some(message));
                    }
                }>"Delete inline image"</button>
            })}
            {editing_index.then(|| view! {
                <button type="button" class="button" on:click=move |_| {
                    if let Err(message) = remove_index.run(()) {
                        error.set(Some(message));
                    }
                }>"Remove from index"</button>
            })}
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub(crate) fn SharedFootnoteTextPanel(
    initial: SharedFootnoteText,
    apply: Callback<Vec<String>, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let plain = initial.context_html.is_none();
    let mut context = initial.context_html.unwrap_or_default().into_iter();
    let words: Vec<_> = initial.words.into_iter().map(|word| word.text).collect();
    let sizes: Vec<_> = words
        .iter()
        .map(|text| text.chars().count().clamp(12, 50))
        .collect();
    let text = RwSignal::new(words);
    let error = RwSignal::new(None::<String>);
    let input = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(input) = input.get() {
            let _ = input.focus();
        }
    });
    let fields = sizes.into_iter().enumerate().map(|(index, size)| {
        let before = context.next().and_then(|markup| shared_note_context_text(&markup));
        let input = if index == 0 { input } else { NodeRef::<html::Input>::new() };
        let label = if plain { "Footnote text".to_owned() } else { format!("Footnote text {}", index + 1) };
        view! {
            {before.map(|text| view! { <span>{text}</span> })}
            <input type="text" node_ref=input size=size.to_string() aria-label=label
                prop:value=move || text.with(|values| values[index].clone())
                on:input=move |event| text.update(|values| values[index] = event_target_value(&event)) />
        }
    }).collect_view();
    let after = context
        .next()
        .and_then(|markup| shared_note_context_text(&markup));
    view! {
        <form class="panel image-panel" aria-label="Edit shared footnote"
            on:submit=move |event| {
                event.prevent_default();
                if let Err(message) = apply.run(text.get_untracked()) {
                    error.set(Some(message));
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }>
            <div class="authoring-actions" role="group" aria-label="Shared footnote text">
                {plain.then(|| view! { <span>"Footnote text"</span> })}
                {fields}
                {after.map(|text| view! { <span>{text}</span> })}
            </div>
            <button type="submit" class="button">"Apply shared text"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

fn shared_note_context_text(markup: &str) -> Option<String> {
    let template: HtmlTemplateElement = document()
        .create_element("template")
        .ok()?
        .dyn_into()
        .ok()?;
    // Read rendered text in an inert fragment and never insert authored HTML into the form.
    template.set_inner_html(markup);
    let content = template.content();
    let hidden = content.query_selector_all("script, style, template").ok()?;
    for index in 0..hidden.length() {
        if let Some(node) = hidden.item(index)
            && let Some(parent) = node.parent_node()
        {
            let _ = parent.remove_child(&node);
        }
    }
    let text = content.text_content()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AttributeAction {
    Set,
    Unset,
    Remove,
}

#[component]
pub fn DocumentAttributesPanel(
    attributes: RwSignal<Vec<HeaderAttribute>>,
    paragraph: Signal<bool>,
    apply: Callback<(AttributeAction, String, String), Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let value = RwSignal::new(String::new());
    let action = RwSignal::new(AttributeAction::Set);
    let readonly = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    view! {
        <form class="panel image-panel" aria-label=move || if paragraph.get() {
                "Attributes before paragraph"
            } else { "Document attributes" }
            on:submit=move |event| {
                event.prevent_default();
                match apply.run((action.get_untracked(), name.get_untracked(), value.get_untracked())) {
                    Ok(()) => message.set(None),
                    Err(error) => message.set(Some(error)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <Show when=move || paragraph.get()>
                <p>"Changes take effect from this paragraph onward."</p>
            </Show>
            <label>"Authored attribute"
                <select aria-label="Authored attribute" on:change=move |event| {
                    let chosen = event_target_value(&event).parse::<usize>().ok();
                    let attribute = chosen.and_then(|index| attributes.with(|entries| entries.get(index).cloned()));
                    if let Some(attribute) = attribute {
                        name.set(attribute.name);
                        action.set(if attribute.value.is_some() { AttributeAction::Set } else { AttributeAction::Unset });
                        value.set(attribute.value.unwrap_or_default());
                        readonly.set(!attribute.editable);
                    } else {
                        name.set(String::new());
                        value.set(String::new());
                        action.set(AttributeAction::Set);
                        readonly.set(false);
                    }
                    message.set(None);
                }>
                    <option value="">"New attribute"</option>
                    {move || attributes.get().into_iter().enumerate().map(|(index, attribute)| {
                        view! {
                            <option value=index.to_string() selected=move || name.with(|name| name == &attribute.name)>
                                {attribute.name.clone()}
                            </option>
                        }
                    }).collect_view()}
                </select>
            </label>
            <label>"Name"
                <input type="text" prop:value=name
                    on:input=move |event| {
                        let entered = event_target_value(&event);
                        readonly.set(attributes.with(|entries| entries.iter().any(|entry| entry.name == entered && !entry.editable)));
                        name.set(entered);
                        message.set(None);
                    } />
            </label>
            <label>"Action"
                <select aria-label="Action" prop:disabled=readonly on:change=move |event| {
                    action.set(match event_target_value(&event).as_str() {
                        "unset" => AttributeAction::Unset,
                        "remove" => AttributeAction::Remove,
                        _ => AttributeAction::Set,
                    });
                }>
                    <option value="set" selected=move || action.get() == AttributeAction::Set>"Set value or enable"</option>
                    <option value="unset" selected=move || action.get() == AttributeAction::Unset>
                        {move || if paragraph.get() { "Unset value or reset sequence" } else { "Explicitly disable" }}
                    </option>
                    <option value="remove" selected=move || action.get() == AttributeAction::Remove>"Remove declaration"</option>
                </select>
            </label>
            <Show when=move || action.get() == AttributeAction::Set>
                <label>"Value"
                    <input type="text" prop:value=value prop:disabled=readonly
                        placeholder="Leave empty to enable as a flag"
                        on:input=move |event| value.set(event_target_value(&event)) />
                </label>
            </Show>
            <button type="submit" class="button" disabled=move || readonly.get() || name.with(|name| name.trim().is_empty())>
                "Apply attribute"
            </button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Close"</button>
            <Show when=move || readonly.get()>
                <p class="image-error">"This declaration can be viewed here. Its source cannot be edited safely."</p>
            </Show>
            {move || message.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
pub fn FindPanel(
    result: RwSignal<Option<(usize, usize, bool)>>,
    message: RwSignal<Option<String>>,
    selection_available: bool,
    search: Callback<(String, bool, bool, bool)>,
    replace: Callback<String>,
    replace_all: Callback<(String, bool, String, bool)>,
    cancel: Callback<()>,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let replacement = RwSignal::new(String::new());
    let case = RwSignal::new(false);
    let searched = RwSignal::new(false);
    let selected_only = RwSignal::new(false);
    let navigate = move |backwards| {
        search.run((
            query.get_untracked(),
            case.get_untracked(),
            backwards,
            selected_only.get_untracked(),
        ));
        searched.set(true);
    };
    view! {
        <form class="panel image-panel" aria-label="Find and replace" node_ref=focus_panel()
            on:submit=move |event| { event.prevent_default(); navigate(false); }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Find" <input type="text" data-panel-focus="" prop:value=query
                on:input=move |event| {
                    query.set(event_target_value(&event));
                    searched.set(false);
                    message.set(None);
                } />
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=case on:change=move |event| {
                    case.set(event_target_checked(&event));
                    searched.set(false);
                } />
                "Match case"
            </label>
            {selection_available.then(|| view! {
                <label class="table-option">
                    <input type="checkbox" prop:checked=selected_only on:change=move |event| {
                        selected_only.set(event_target_checked(&event));
                        searched.set(false);
                        result.set(None);
                        message.set(None);
                    } />
                    "Limit to selection"
                </label>
            })}
            <button type="button" class="button" disabled=move || query.with(|query| query.is_empty())
                on:click=move |_| navigate(true)>"Previous match"</button>
            <button type="submit" class="button" disabled=move || query.with(|query| query.is_empty())>"Next match"</button>
            <label>"Replace with" <input type="text" prop:value=replacement
                on:input=move |event| replacement.set(event_target_value(&event)) />
            </label>
            <button type="button" class="button" disabled=move || !searched.get() || !result.with(|result| result.is_some_and(|(_, _, editable)| editable))
                on:click=move |_| {
                    replace.run(replacement.get_untracked());
                    searched.set(false);
                }>"Replace match"</button>
            <button type="button" class="button" disabled=move || query.with(|query| query.is_empty())
                on:click=move |_| {
                    replace_all.run((query.get_untracked(), case.get_untracked(), replacement.get_untracked(), selected_only.get_untracked()));
                    searched.set(false);
                }>"Replace all editable matches"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Close"</button>
            <span role="status">{move || message.get().or_else(|| {
                searched.get().then(|| match result.get() {
                    Some((position, count, true)) => format!("Match {position} of {count}"),
                    Some((position, count, false)) => format!("Match {position} of {count} in read-only text"),
                    None => "No matches".into(),
                })
            })}</span>
        </form>
    }
}

#[component]
pub fn BlockPropertiesPanel(
    properties: RwSignal<BlockProperties>,
    apply: Callback<BlockProperties, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let error = RwSignal::new(None::<String>);
    let has_quote = properties.with_untracked(|props| props.quote.is_some());
    let has_code = properties.with_untracked(|props| props.code.is_some());
    view! {
        <form class="panel image-panel" aria-label="Block properties" node_ref=focus_panel()
            on:submit=move |event| {
                event.prevent_default();
                match apply.run(properties.get_untracked()) {
                    Ok(()) => cancel.run(()),
                    Err(message) => error.set(Some(message)),
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && !event.is_composing() {
                    event.prevent_default();
                    cancel.run(());
                }
            }
        >
            <label>"Title" <input type="text" data-panel-focus=""
                prop:value=move || properties.with(|settings| settings.title.clone())
                on:input=move |event| properties.update(|settings| settings.title = event_target_value(&event)) />
            </label>
            <label>"Anchor ID" <input type="text"
                prop:value=move || properties.with(|settings| settings.anchor.clone())
                on:input=move |event| properties.update(|settings| settings.anchor = event_target_value(&event)) />
            </label>
            <label>"Style roles" <input type="text" placeholder="Separate role names with spaces"
                prop:value=move || properties.with(|settings| settings.roles.clone())
                on:input=move |event| properties.update(|settings| settings.roles = event_target_value(&event)) />
            </label>
            <label>"Text alignment"
                <select aria-label="Text alignment" on:change=move |event| properties.update(|settings| settings.alignment = event_target_value(&event))>
                    {[
                        ("", "Template default"), ("left", "Left"), ("center", "Center"),
                        ("right", "Right"), ("justify", "Justified"),
                    ].into_iter().map(|(value, label)| view! {
                        <option value=value selected=move || properties.with(|settings| settings.alignment == value)>{label}</option>
                    }).collect_view()}
                </select>
            </label>
            <label class="table-option">
                <input type="checkbox" prop:checked=move || properties.with(|settings| settings.keep_together)
                    on:change=move |event| properties.update(|settings| settings.keep_together = event_target_checked(&event)) />
                "Keep together in PDF"
            </label>
            <Show when=move || properties.with(|settings| settings.disclosure.is_some())>
                <label class="table-option">
                    <input type="checkbox"
                        prop:checked=move || properties.with(|settings| settings.disclosure.is_some_and(|disclosure| disclosure.enabled))
                        on:change=move |event| properties.update(|settings| {
                            if let Some(disclosure) = &mut settings.disclosure {
                                disclosure.enabled = event_target_checked(&event);
                                disclosure.expanded &= disclosure.enabled;
                            }
                        }) />
                    "Collapsible in HTML"
                </label>
                <Show when=move || properties.with(|settings| settings.disclosure.is_some_and(|disclosure| disclosure.enabled))>
                    <label class="table-option">
                        <input type="checkbox"
                            prop:checked=move || properties.with(|settings| settings.disclosure.is_some_and(|disclosure| disclosure.expanded))
                            on:change=move |event| properties.update(|settings| {
                                if let Some(disclosure) = &mut settings.disclosure {
                                    disclosure.expanded = event_target_checked(&event);
                                }
                            }) />
                        "Start expanded in HTML"
                    </label>
                </Show>
            </Show>
            <Show when=move || properties.with(|settings| settings.verbatim_fit.is_some())>
                <label class="table-option">
                    <input type="checkbox"
                        prop:checked=move || properties.with(|settings| settings.verbatim_fit == Some(true))
                        on:change=move |event| properties.update(|settings| {
                            settings.verbatim_fit = Some(event_target_checked(&event));
                        }) />
                    "Shrink text to fit PDF page width"
                </label>
            </Show>
            <Show when=move || properties.with(|settings|
                settings.verbatim_layout.is_some()
                    && settings.substitutions.as_ref().is_none_or(Vec::is_empty))>
                <label>"Tab width (columns)"
                    <input type="text" inputmode="numeric" placeholder="Document default"
                        prop:value=move || properties.with(|props| props.verbatim_layout.as_ref()
                            .map(|layout| layout.tab_size.clone()).unwrap_or_default())
                        on:input=move |event| properties.update(|props| {
                            if let Some(layout) = &mut props.verbatim_layout {
                                layout.tab_size = event_target_value(&event);
                            }
                        }) />
                </label>
                <label>"Indent (columns)"
                    <input type="text" inputmode="numeric" placeholder="Keep original"
                        prop:value=move || properties.with(|props| props.verbatim_layout.as_ref()
                            .map(|layout| layout.indent.clone()).unwrap_or_default())
                        on:input=move |event| properties.update(|props| {
                            if let Some(layout) = &mut props.verbatim_layout {
                                layout.indent = event_target_value(&event);
                            }
                        }) />
                </label>
            </Show>
            <Show when=move || properties.with(|settings| settings.substitutions.is_some())>
                <SubstitutionFields properties />
            </Show>
            <Show when=move || has_quote>
                <label>"Attribution" <input type="text"
                    prop:value=move || properties.with(|props| props.quote.as_ref().map(|quote| quote.attribution.clone()).unwrap_or_default())
                    on:input=move |event| properties.update(|props| {
                        if let Some(quote) = &mut props.quote { quote.attribution = event_target_value(&event); }
                    }) />
                </label>
                <label>"Citation" <input type="text"
                    prop:value=move || properties.with(|props| props.quote.as_ref().map(|quote| quote.citation.clone()).unwrap_or_default())
                    on:input=move |event| properties.update(|props| {
                        if let Some(quote) = &mut props.quote { quote.citation = event_target_value(&event); }
                    }) />
                </label>
            </Show>
            <Show when=move || has_code>
                <label>"Language" <input type="text" placeholder="Template default"
                    prop:value=move || properties.with(|props| props.code.as_ref().map(|code| code.language.clone()).unwrap_or_default())
                    on:input=move |event| properties.update(|props| {
                        if let Some(code) = &mut props.code { code.language = event_target_value(&event); }
                    }) />
                </label>
                <label class="table-option">
                    <input type="checkbox" prop:checked=move || properties.with(|props| props.code.as_ref().is_some_and(|code| code.line_numbers))
                        on:change=move |event| properties.update(|props| {
                            if let Some(code) = &mut props.code { code.line_numbers = event_target_checked(&event); }
                        }) />
                    "Show line numbers"
                </label>
                <label>"First line number"
                    <input type="text" inputmode="numeric" placeholder="1 (default)"
                        prop:value=move || properties.with(|props| props.code.as_ref()
                            .map(|code| code.line_start.clone()).unwrap_or_default())
                        on:input=move |event| properties.update(|props| {
                            if let Some(code) = &mut props.code { code.line_start = event_target_value(&event); }
                        }) />
                </label>
                <label>"Highlighted line numbers"
                    <input type="text" placeholder="2, 4, 7–9"
                        prop:value=move || properties.with(|props| props.code.as_ref()
                            .map(|code| code.highlighted_lines.clone()).unwrap_or_default())
                        on:input=move |event| properties.update(|props| {
                            if let Some(code) = &mut props.code { code.highlighted_lines = event_target_value(&event); }
                        }) />
                </label>
            </Show>
            <button type="submit" class="button">"Apply block properties"</button>
            <button type="button" class="button" on:click=move |_| cancel.run(())>"Cancel"</button>
            {move || error.get().map(|message| view! { <p class="image-error" role="alert">{message}</p> })}
        </form>
    }
}

#[component]
fn SubstitutionFields(properties: RwSignal<BlockProperties>) -> impl IntoView {
    let step = RwSignal::new("normal".to_owned());
    let mode = RwSignal::new("only".to_owned());
    view! {
        <details>
            <summary>"Text processing"</summary>
            <label>"Processing step"
                <select aria-label="Processing step" on:change=move |event| step.set(event_target_value(&event))>
                    {SUBSTITUTION_STEPS.iter().map(|&(value, label)| view! { <option value=value>{label}</option> }).collect_view()}
                </select>
            </label>
            <label>"Change"
                <select aria-label="Change" on:change=move |event| mode.set(event_target_value(&event))>
                    <option value="only">"Use as a step"</option>
                    <option value="prepend">"Add before default steps"</option>
                    <option value="append">"Add after default steps"</option>
                    <option value="remove">"Skip a default step"</option>
                </select>
            </label>
            <button type="button" class="button" on:click=move |_| {
                let name = step.get_untracked();
                let token = match mode.get_untracked().as_str() {
                    "prepend" => format!("{name}+"),
                    "append" => format!("+{name}"),
                    "remove" => format!("-{name}"),
                    _ => name,
                };
                properties.update(|props| {
                    if let Some(steps) = &mut props.substitutions && !steps.contains(&token) {
                        steps.push(token);
                    }
                });
            }>"Add processing step"</button>
            <ol aria-label="Processing order">
                {move || properties.with(|props| props.substitutions.clone()).unwrap_or_default().into_iter().enumerate().map(|(index, token)| {
                    let (name, action) = if let Some(name) = token.strip_prefix('-') { (name, "Skip ") }
                    else if let Some(name) = token.strip_prefix('+') { (name, "Add last: ") }
                    else if let Some(name) = token.strip_suffix('+') { (name, "Add first: ") }
                    else { (token.as_str(), "") };
                    let label = SUBSTITUTION_STEPS.iter().find(|&(key, _)| *key == name).map_or(name, |(_, label)| label);
                    let label = format!("{action}{label}");
                    view! {
                        <li>
                            <span>{label}</span>
                            <button type="button" class="button" disabled=index == 0 on:click=move |_| {
                                properties.update(|props| {
                                    if let Some(steps) = &mut props.substitutions && index > 0 && index < steps.len() {
                                        steps.swap(index, index - 1);
                                    }
                                });
                            }>"Move earlier"</button>
                            <button type="button" class="button" on:click=move |_| {
                                properties.update(|props| {
                                    if let Some(steps) = &mut props.substitutions && index < steps.len() {
                                        steps.remove(index);
                                    }
                                });
                            }>"Remove step"</button>
                        </li>
                    }
                }).collect_view()}
            </ol>
            <button type="button" class="button" on:click=move |_| properties.update(|props| {
                if let Some(steps) = &mut props.substitutions { steps.clear(); }
            })>"Use default processing"</button>
        </details>
    }
}
