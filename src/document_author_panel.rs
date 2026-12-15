//! Author names and contacts in document settings.

use leptos::prelude::*;

use crate::document_settings::AuthorDetails;

#[component]
pub(crate) fn DocumentAuthorFields(authors: RwSignal<Vec<AuthorDetails>>) -> impl IntoView {
    view! {
        <fieldset class="document-author-fields">
            <legend>"Authors"</legend>
            <For each=move || 0..authors.with(|authors| authors.len().max(1)) key=|index| *index
                children=move |index| view! { <AuthorFields authors=authors index=index/> }
            />
            <button type="button" class="button" on:click=move |_| authors.update(|authors| {
                authors.resize_with(authors.len().max(1) + 1, AuthorDetails::default);
            })>
                "Add author"
            </button>
        </fieldset>
    }
}

#[component]
fn AuthorFields(authors: RwSignal<Vec<AuthorDetails>>, index: usize) -> impl IntoView {
    let number = index + 1;
    let name_label = if index == 0 {
        "Author".to_owned()
    } else {
        format!("Author {number}")
    };
    let contact_label = if index == 0 {
        "Email or website".to_owned()
    } else {
        format!("Email or website {number}")
    };
    let up_label = format!("Move author {number} up");
    let down_label = format!("Move author {number} down");
    let remove_label = format!("Remove author {number}");
    view! {
        <div class="document-author-row">
            <label>{name_label}
                <input type="text" autocomplete="off"
                    prop:value=move || authors.with(|authors| authors.get(index).map(|author| author.name.clone()).unwrap_or_default())
                    on:input=move |event| authors.update(|authors| {
                        if authors.len() <= index {
                            authors.resize_with(index + 1, AuthorDetails::default);
                        }
                        authors[index].name = event_target_value(&event);
                    })
                />
            </label>
            <label>{contact_label}
                <input type="text" autocomplete="off"
                    prop:value=move || authors.with(|authors| authors.get(index).map(|author| author.email.clone()).unwrap_or_default())
                    on:input=move |event| authors.update(|authors| {
                        if authors.len() <= index {
                            authors.resize_with(index + 1, AuthorDetails::default);
                        }
                        authors[index].email = event_target_value(&event);
                    })
                />
            </label>
            <div class="document-author-actions">
                <Show when=move || authors.with(|authors| authors.len() > 1)>
                    <button class="button" type="button" aria-label=up_label.clone() title=up_label.clone()
                        disabled=index == 0
                        on:click=move |_| authors.update(|authors| {
                            if index > 0 && index < authors.len() { authors.swap(index, index - 1); }
                        })
                    >"↑"</button>
                    <button class="button" type="button" aria-label=down_label.clone() title=down_label.clone()
                        disabled=move || authors.with(|authors| index + 1 >= authors.len())
                        on:click=move |_| authors.update(|authors| {
                            if index + 1 < authors.len() { authors.swap(index, index + 1); }
                        })
                    >"↓"</button>
                </Show>
                <button class="button" type="button" aria-label=remove_label.clone() title=remove_label
                    disabled=move || authors.with(Vec::is_empty)
                    on:click=move |_| authors.update(|authors| {
                        if index < authors.len() { authors.remove(index); }
                    })
                >"Remove"</button>
            </div>
        </div>
    }
}
