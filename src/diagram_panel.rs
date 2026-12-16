//! Visual form for named nodes and connections in local diagrams.

use crate::i18n::{tr, ui};
use leptos::prelude::*;
use web_sys::KeyboardEvent;

use crate::{
    diagram_arrow::ArrowStyle,
    diagram_edit::{Connection, Diagram, Direction, Kind, Member, ParticipantKind, Shape},
    diagram_node::RecordLayout,
};

#[component]
pub(crate) fn DiagramPanel(
    initial: Diagram,
    editing: bool,
    apply: Callback<Diagram, Result<(), String>>,
    cancel: Callback<()>,
) -> impl IntoView {
    let kind = initial.kind;
    let graph = kind == Kind::Graphviz;
    let label = kind.form_name(editing);
    let (members, member, add_member, remove_member) = if graph {
        ("Nodes", "Node", "Add node", "Remove node")
    } else {
        (
            "Participants",
            "Participant",
            "Add participant",
            "Remove participant",
        )
    };
    let (connections, connection, add_connection, remove_connection) = if graph {
        ("Arrows", "Arrow label", "Add arrow", "Remove arrow")
    } else {
        ("Messages", "Message", "Add message", "Remove message")
    };
    let action = if editing {
        "Apply diagram changes"
    } else {
        "Insert diagram"
    };
    let settings = RwSignal::new(initial);
    let error = RwSignal::new(None::<String>);

    view! {
        <form class="panel authoring-panel diagram-panel" aria-label=ui(label) node_ref=crate::authoring_panel::focus_panel()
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
                    event.stop_propagation();
                    cancel.run(());
                }
            }
        >
            <label>
                {tr("Title")}
                <input type="text" data-panel-focus="" prop:value=move || settings.with(|value| value.title.clone())
                    on:input=move |event| settings.update(|value| value.title = event_target_value(&event)) />
            </label>
            {graph.then(|| view! {
                <label>
                    {tr("Layout direction")}
                    <select on:change=move |event| {
                        if let Some(direction) = Direction::from_value(&event_target_value(&event)) {
                            settings.update(|value| value.direction = direction);
                        }
                    }>
                        {Direction::OPTIONS.into_iter().map(|(direction, code, label)| view! {
                            <option value=code selected=move || settings.with(|value| value.direction == direction)>{ui(label)}</option>
                        }).collect_view()}
                    </select>
                </label>
            })}
            {graph.then(|| view! {
                <fieldset class="authoring-body">
                    <legend>{tr("Groups")}</legend>
                    <For each=move || 0..settings.with(|value| value.groups.len()) key=|i| *i
                        children=move |index| view! {
                            <div class="authoring-actions">
                                <label>
                                    {crate::i18n::ui(format!("Group {} name", index + 1))}
                                    <input type="text"
                                        prop:value=move || settings.with(|value| value.groups.get(index).map(|group| group.name.clone()).unwrap_or_default())
                                        on:input=move |event| settings.update(|value| {
                                            if let Some(group) = value.groups.get_mut(index) {
                                                group.name = event_target_value(&event);
                                            }
                                        }) />
                                </label>
                                <GroupParent settings=settings index=index />
                                <button type="button" class="button" aria-label=crate::i18n::ui(format!("Remove group {}", index + 1))
                                    on:click=move |_| settings.update(|value| value.remove_group(index))>
                                    {tr("Remove group")}
                                </button>
                            </div>
                        }
                    />
                    <button type="button" class="button"
                        on:click=move |_| settings.update(|value| value.groups.push(Default::default()))>
                        {tr("Add group")}
                    </button>
                </fieldset>
            })}
            <fieldset class="authoring-body">
                <legend>{ui(members)}</legend>
                <For each=move || 0..settings.with(|value| value.members.len()) key=|i| *i
                    children=move |index| view! {
                        <div class="authoring-actions">
                            <label>
                                {crate::i18n::ui(format!("{member} {}", index + 1))}
                                <input type="text"
                                    prop:value=move || settings.with(|value| value.members.get(index).map(|member| member.name.clone()).unwrap_or_default())
                                    on:input=move |event| settings.update(|value| {
                                        if let Some(member) = value.members.get_mut(index) {
                                            member.name = event_target_value(&event);
                                        }
                                    }) />
                            </label>
                            {graph.then(|| view! { <NodeShape settings index /> })}
                            <Show when=move || graph && settings.with(|value| {
                                value.members.get(index).is_some_and(|node| node.shape.is_record())
                            })>
                                <RecordFields settings index />
                            </Show>
                            {graph.then(|| view! { <GraphNodeAppearance settings index /> })}
                            {(!graph).then(|| view! { <SequenceParticipant settings=settings index=index /> })}
                            <Show when=move || graph && settings.with(|value| !value.groups.is_empty())>
                                <NodeGroup settings index />
                            </Show>
                            <button type="button" class="button"
                                aria-label=crate::i18n::ui(format!("{remove_member} {} and its {}", index + 1, connections.to_lowercase()))
                                disabled=move || settings.with(|value| value.members.len() <= kind.minimum_members())
                                on:click=move |_| settings.update(|value| value.remove_member(index))>
                                {ui(remove_member)}
                            </button>
                        </div>
                    }
                />
                <button type="button" class="button"
                    on:click=move |_| settings.update(|value| value.members.push(Member::default()))>
                    {ui(add_member)}
                </button>
            </fieldset>
            <fieldset class="authoring-body">
                <legend>{ui(connections)}</legend>
                <For each=move || 0..settings.with(|value| value.connections.len()) key=|i| *i
                    children=move |index| view! {
                        <div class="authoring-actions">
                            <Endpoint settings index graph sending=true />
                            <Endpoint settings index graph sending=false />
                            <label>
                                {crate::i18n::ui(format!("{connection} {}", index + 1))}
                                <input type="text"
                                    prop:value=move || settings.with(|value| value.connections.get(index).map(|message| message.text.clone()).unwrap_or_default())
                                    on:input=move |event| settings.update(|value| {
                                        if let Some(message) = value.connections.get_mut(index) {
                                            message.text = event_target_value(&event);
                                        }
                                    }) />
                            </label>
                            {(!graph).then(|| view! { <label>
                                <input type="checkbox" aria-label=crate::i18n::ui(format!("Dashed reply for message {}", index + 1))
                                    prop:checked=move || settings.with(|value| value.connections.get(index).is_some_and(|message| message.reply))
                                    on:change=move |event| settings.update(|value| {
                                        if let Some(message) = value.connections.get_mut(index) {
                                            message.reply = event_target_checked(&event);
                                        }
                                    }) />
                                {tr("Dashed reply")}
                            </label> })}
                            {graph.then(|| view! { <GraphArrowFields settings=settings index=index /> })}
                            <button type="button" class="button" aria-label=crate::i18n::ui(format!("{remove_connection} {}", index + 1))
                                on:click=move |_| settings.update(|value| {
                                    if index < value.connections.len() {
                                        value.connections.remove(index);
                                    }
                                })>
                                {ui(remove_connection)}
                            </button>
                        </div>
                    }
                />
                <button type="button" class="button"
                    on:click=move |_| settings.update(|value| value.connections.push(Connection {
                        to: usize::from(value.members.len() > 1), ..Connection::default()
                    }))>
                    {ui(add_connection)}
                </button>
            </fieldset>
            <div class="authoring-actions">
                <button class="button" type="submit">{ui(action)}</button>
                <button class="button" type="button" on:click=move |_| cancel.run(())>{tr("Cancel")}</button>
            </div>
            {move || error.get().map(|message| view! { <p class="authoring-error" role="alert">{ui(message)}</p> })}
        </form>
    }
}

#[component]
fn SequenceParticipant(settings: RwSignal<Diagram>, index: usize) -> impl IntoView {
    view! {
        <label>{crate::i18n::ui(format!("Kind for participant {}", index + 1))}
            <select aria-label=crate::i18n::ui(format!("Kind for participant {}", index + 1))
                on:change=move |event| settings.update(|diagram| {
                    if let Some(kind) = ParticipantKind::from_value(&event_target_value(&event))
                        && let Some(participant) = diagram.members.get_mut(index)
                    {
                        participant.participant = kind;
                    }
                })>
                {ParticipantKind::OPTIONS.iter().map(|&(code, label)| view! {
                    <option value=code selected=move || settings.with(|value| value.members.get(index)
                        .is_some_and(|member| member.participant.0 == code))>{ui(label)}</option>
                }).collect_view()}
            </select>
        </label>
    }
}

#[component]
fn GraphArrowFields(settings: RwSignal<Diagram>, index: usize) -> impl IntoView {
    let destination = move || {
        settings.with(|value| {
            value
                .connections
                .get(index)
                .is_some_and(|arrow| !matches!(arrow.appearance.ends.as_str(), "back" | "none"))
        })
    };
    let origin = move || {
        settings.with(|value| {
            value
                .connections
                .get(index)
                .is_some_and(|arrow| matches!(arrow.appearance.ends.as_str(), "back" | "both"))
        })
    };
    view! {
        <details>
            <summary>{tr("Line and arrowheads")}</summary>
            <label>{crate::i18n::ui(format!("Arrow ends for arrow {}", index + 1))}
                <select aria-label=crate::i18n::ui(format!("Arrow ends for arrow {}", index + 1))
                    on:change=move |event| settings.update(|value| {
                        if let Some(arrow) = value.connections.get_mut(index) {
                            arrow.appearance.ends = event_target_value(&event);
                        }
                    })>
                    {ArrowStyle::ENDS.iter().map(|&(code, label)| view! {
                        <option value=code selected=move || settings.with(|value| value.connections.get(index)
                            .is_some_and(|arrow| arrow.appearance.ends == code))>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <label>{crate::i18n::ui(format!("Line style for arrow {}", index + 1))}
                <select aria-label=crate::i18n::ui(format!("Line style for arrow {}", index + 1))
                    on:change=move |event| settings.update(|value| {
                        if let Some(arrow) = value.connections.get_mut(index) {
                            arrow.appearance.line = event_target_value(&event);
                        }
                    })>
                    {ArrowStyle::LINES.iter().map(|&(code, label)| view! {
                        <option value=code selected=move || settings.with(|value| value.connections.get(index)
                            .is_some_and(|arrow| arrow.appearance.line == code))>{ui(label)}</option>
                    }).collect_view()}
                </select>
            </label>
            <Show when=destination><ArrowShapes settings=settings index=index destination=true /></Show>
            <Show when=origin><ArrowShapes settings=settings index=index destination=false /></Show>
            <Show when=move || destination() || origin()>
                <label>{crate::i18n::ui(format!("Arrowhead scale for arrow {}", index + 1))}
                    <input type="text" inputmode="decimal" placeholder=tr("Default")
                        prop:value=move || settings.with(|value| value.connections.get(index)
                            .map(|arrow| arrow.appearance.scale.clone()).unwrap_or_default())
                        on:input=move |event| settings.update(|value| {
                            if let Some(arrow) = value.connections.get_mut(index) {
                                arrow.appearance.scale = event_target_value(&event);
                            }
                        }) />
                </label>
            </Show>
        </details>
    }
}

#[component]
fn ArrowShapes(settings: RwSignal<Diagram>, index: usize, destination: bool) -> impl IntoView {
    let end = if destination { "Destination" } else { "Origin" };
    let parts = move || {
        settings.with(|value| {
            value
                .connections
                .get(index)
                .map(|arrow| {
                    if destination {
                        arrow.appearance.destination.clone()
                    } else {
                        arrow.appearance.origin.clone()
                    }
                })
                .unwrap_or_default()
        })
    };
    let choices = move || ArrowStyle::shapes();
    view! {
        <For each=move || 0..(parts().len() + 1).min(ArrowStyle::MAX_PARTS) key=|piece| *piece
            children=move |piece| view! {
                <label>{crate::i18n::ui(format!("{end} shape {} for arrow {}", piece + 1, index + 1))}
                    <select aria-label=crate::i18n::ui(format!("{end} shape {} for arrow {}", piece + 1, index + 1))
                        on:change=move |event| settings.update(|value| {
                            let Some(arrow) = value.connections.get_mut(index) else { return };
                            let parts = if destination { &mut arrow.appearance.destination } else { &mut arrow.appearance.origin };
                            let shape = event_target_value(&event);
                            match parts.get_mut(piece) {
                                Some(current) if !shape.is_empty() => *current = shape,
                                Some(_) => { parts.remove(piece); }
                                None if !shape.is_empty() => parts.push(shape),
                                None => {}
                            }
                        })>
                        <option value="" selected=move || parts().get(piece).is_none()>
                            {if piece == 0 { "Default" } else { "No additional shape" }}
                        </option>
                        {choices().into_iter().map(|(code, label)| view! {
                            <option value=code selected=move || parts().get(piece).map(String::as_str) == Some(code)>{ui(label)}</option>
                        }).collect_view()}
                    </select>
                </label>
            } />
    }
}

#[component]
fn GroupParent(settings: RwSignal<Diagram>, index: usize) -> impl IntoView {
    let parents = move || {
        settings.with(|value| {
            (0..value.groups.len())
                .filter(|&parent| value.valid_group_parent(index, Some(parent)))
                .collect::<Vec<_>>()
        })
    };
    view! {
        <label>
            {crate::i18n::ui(format!("Parent group for group {}", index + 1))}
            <select aria-label=crate::i18n::ui(format!("Parent group for group {}", index + 1))
                on:change=move |event| {
                    let parent = event_target_value(&event).parse().ok();
                    settings.update(|value| {
                        if value.valid_group_parent(index, parent)
                            && let Some(group) = value.groups.get_mut(index)
                        {
                            group.parent = parent;
                        }
                    });
                }>
                <option value="" selected=move || settings.with(|value|
                    value.groups.get(index).is_none_or(|group| group.parent.is_none())
                )>{tr("No parent group")}</option>
                <For each=parents key=|parent| *parent children=move |parent| view! {
                    <option value=parent selected=move || settings.with(|value|
                        value.groups.get(index).is_some_and(|group| group.parent == Some(parent))
                    )>{move || settings.with(|value| value.group_label(parent))}</option>
                } />
            </select>
        </label>
    }
}

#[component]
fn NodeGroup(settings: RwSignal<Diagram>, index: usize) -> impl IntoView {
    view! {
        <label>
            {crate::i18n::ui(format!("Group for node {}", index + 1))}
            <select aria-label=crate::i18n::ui(format!("Group for node {}", index + 1)) on:change=move |event| {
                let group = event_target_value(&event).parse().ok();
                settings.update(|value| {
                    if let Some(member) = value.members.get_mut(index) {
                        member.group = group;
                    }
                });
            }>
                <option value="" selected=move || settings.with(|value|
                    value.members.get(index).is_none_or(|member| member.group.is_none())
                )>{tr("No group")}</option>
                <For each=move || 0..settings.with(|value| value.groups.len()) key=|group| *group
                    children=move |group| view! {
                        <option value=group selected=move || settings.with(|value|
                            value.members.get(index).is_some_and(|member| member.group == Some(group))
                        )>
                            {move || settings.with(|value| value.group_label(group))}
                        </option>
                    }
                />
            </select>
        </label>
    }
}

#[component]
fn NodeShape(settings: RwSignal<Diagram>, index: usize) -> impl IntoView {
    view! {
        <label>
            {crate::i18n::ui(format!("Shape for node {}", index + 1))}
            <select on:change=move |event| {
                if let Some(shape) = Shape::from_value(&event_target_value(&event)) {
                    settings.update(|value| {
                        if let Some(member) = value.members.get_mut(index) {
                            member.shape = shape;
                        }
                    });
                }
            }>
                {Shape::options().map(|(shape, label)| view! {
                    <option value=shape.value() disabled=move || !shape.is_record() && settings.with(|value|
                        value.members.get(index).is_some_and(|member| !member.record.fields.is_empty() || !member.record.ports.is_empty()))
                        selected=move || settings.with(|value|
                        value.members.get(index).is_some_and(|member| member.shape == shape))>{ui(label)}</option>
                }).collect_view()}
            </select>
        </label>
    }
}

#[component]
fn RecordFields(settings: RwSignal<Diagram>, index: usize) -> impl IntoView {
    let node = index + 1;
    let count = move || settings.with(|value| {
        value.members.get(index).map_or(0, |member| member.record.fields.len())
    });
    view! {
        <fieldset class="authoring-body record-fields">
            <legend>{crate::i18n::ui(format!("Record fields for node {node}"))}</legend>
            <label>
                {crate::i18n::ui(format!("Field layout for node {node}"))}
                <select on:change=move |event| {
                    let chosen = event_target_value(&event);
                    if let Some((layout, ..)) = RecordLayout::OPTIONS.into_iter()
                        .find(|(_, key, ..)| *key == chosen)
                    {
                        settings.update(|diagram| {
                            if let Some(member) = diagram.members.get_mut(index) {
                                member.record.layout = layout;
                            }
                        });
                    }
                }>
                    {RecordLayout::OPTIONS.into_iter().map(|(layout, code, vertical, horizontal)| view! {
                        <option value=code
                            disabled=move || settings.with(|value| value.members.get(index)
                                .is_none_or(|member| !member.record.supports_layout(layout)))
                            selected=move || settings.with(|value| value.members.get(index)
                                .is_some_and(|member| member.record.layout == layout))>
                            {move || settings.with(|value| match value.direction {
                                Direction::LeftToRight | Direction::RightToLeft => horizontal,
                                _ => vertical,
                            })}
                        </option>
                    }).collect_view()}
                </select>
            </label>
            <RecordFieldTools settings index position=0usize />
            <For each=move || 0..count() key=|i| *i children=move |field| {
                let number = field + 1;
                view! {
                    <div class="authoring-actions" style:margin-inline-start=move || settings.with(|value| {
                        let depth = value.members.get(index).map_or(0, |member| member.record.depth(number));
                        format!("{}rem", depth.min(5))
                    })>
                        <label>
                            {crate::i18n::ui(format!("Field {number} for node {node}"))}
                            <input type="text"
                                prop:value=move || settings.with(|value| value.members.get(index)
                                    .and_then(|member| member.record.fields.get(field)).cloned().unwrap_or_default())
                                on:input=move |event| settings.update(|value| {
                                    if let Some(text) = value.members.get_mut(index)
                                        .and_then(|member| member.record.fields.get_mut(field))
                                    {
                                        *text = event_target_value(&event);
                                    }
                                }) />
                        </label>
                        {[("earlier", -1isize), ("later", 1)].into_iter().map(|(direction, delta)| view! {
                            <button type="button" class="button"
                                aria-label=crate::i18n::ui(format!("Move field {number} {direction} for node {node}"))
                                disabled=move || field.checked_add_signed(delta).is_none_or(|next| next >= count())
                                on:click=move |_| settings.update(|diagram| {
                                    if let Some(next) = number.checked_add_signed(delta) {
                                        diagram.move_field(index, number, Some(next));
                                    }
                                })>
                                {crate::i18n::ui(format!("Move {direction}"))}
                            </button>
                        }).collect_view()}
                        <button type="button" class="button" aria-label=crate::i18n::ui(format!("Remove field {number} for node {node}"))
                            disabled=move || settings.with(|value| value.field_connected(index, Some(number)))
                            on:click=move |_| settings.update(|value| value.move_field(index, number, None))>{tr("Remove field")}</button>
                        <RecordFieldTools settings index position=number />
                    </div>
                }
            } />
            <button type="button" class="button" aria-label=crate::i18n::ui(format!("Add field for node {node}"))
                on:click=move |_| settings.update(|value| {
                    if let Some(member) = value.members.get_mut(index) {
                        member.record.fields.push(String::new());
                    }
                })>{tr("Add field")}</button>
            <Show when=move || count() != 0>
                <button type="button" class="button"
                    aria-label=crate::i18n::ui(format!("Combine fields into node {node} name"))
                    disabled=move || settings.with(|value| value.field_connected(index, None))
                    title=tr("Keep the text in one label to choose a different shape")
                    on:click=move |_| settings.update(|value| {
                        if let Some(member) = value.members.get_mut(index) {
                            member.name = std::iter::once(&member.name)
                                .chain(&member.record.fields)
                                .map(|field| field.trim())
                                .filter(|field| !field.is_empty())
                                .collect::<Vec<_>>().join(" · ");
                            member.record = Default::default();
                        }
                    })>{tr("Combine fields into name")}</button>
            </Show>
        </fieldset>
    }
}

#[component]
fn RecordFieldTools(settings: RwSignal<Diagram>, index: usize, position: usize) -> impl IntoView {
    let node = index + 1;
    let field = if position == 0 { "name".to_string() } else { format!("field {position}") };
    let connected = move || settings.with(|diagram| diagram.field_connected(index, Some(position)));
    let depth = move || settings.with(|diagram| diagram.members.get(index)
        .map_or(0, |member| member.record.depth(position)));
    view! {
        <div class="authoring-actions">
            <button type="button" class="button"
                aria-label=crate::i18n::ui(format!("Group {field} with next for node {node}"))
                title=tr("Group these adjacent fields and turn their layout by a quarter turn")
                disabled=move || settings.with(|diagram| diagram.members.get(index)
                    .is_none_or(|member| !member.record.can_group(position)))
                on:click=move |_| settings.update(|diagram| {
                    if let Some(member) = diagram.members.get_mut(index) {
                        member.record.group_next(position);
                    }
                })>{tr("Group with next")}</button>
            <button type="button" class="button"
                aria-label=crate::i18n::ui(format!("Ungroup {field} for node {node}"))
                disabled=move || depth() == 0
                on:click=move |_| settings.update(|diagram| {
                    if let Some(member) = diagram.members.get_mut(index) {
                        member.record.ungroup(position);
                    }
                })>{tr("Ungroup")}</button>
            <Show when=move || depth() != 0>
                <small>{move || crate::i18n::text(format!("Group level {}", depth()))}</small>
            </Show>
            <label>
                {crate::i18n::ui(format!("Connection name for {field} of node {node}"))}
                <input type="text" placeholder=tr("Automatic when linked")
                    prop:value=move || settings.with(|diagram| diagram.members.get(index)
                        .and_then(|member| member.record.ports.get(&position))
                        .map(|port| port.name.clone()).unwrap_or_default())
                    on:input=move |event| settings.update(|diagram| {
                        if let Some(member) = diagram.members.get_mut(index) {
                            let name = event_target_value(&event);
                            if name.is_empty() {
                                member.record.ports.remove(&position);
                            } else {
                                member.record.ensure_port(position);
                                if let Some(port) = member.record.ports.get_mut(&position) {
                                    port.name = name;
                                }
                            }
                        }
                    }) />
            </label>
            <Show when=connected>
                <small>{tr("An arrow uses this field. Redirect the arrow before removing the field.")}</small>
            </Show>
        </div>
    }
}

#[component]
fn GraphNodeAppearance(settings: RwSignal<Diagram>, index: usize) -> impl IntoView {
    view! {
        <details>
            <summary>{crate::i18n::ui(format!("Appearance for node {}", index + 1))}</summary>
            {crate::diagram_node::Appearance::styles().map(|(code, label)| view! {
                <label>
                    <input type="checkbox" aria-label=crate::i18n::ui(format!("{label} for node {}", index + 1))
                        prop:checked=move || settings.with(|diagram| diagram.members.get(index)
                            .is_some_and(|node| node.appearance.styles.iter().any(|style| style == code)))
                        on:change=move |event| settings.update(|diagram| {
                            if let Some(node) = diagram.members.get_mut(index) {
                                let styles = &mut node.appearance.styles;
                                styles.retain(|style| style != code);
                                if event_target_checked(&event) {
                                    styles.push(code.into());
                                }
                            }
                        }) />
                    {ui(label)}
                </label>
            }).collect_view()}
            <GraphNodeColor settings index field="color" label="Outline color" default="#000000" />
            <GraphNodeColor settings index field="fillcolor" label="Fill color" default="#d3d3d3" />
            <GraphNodeColor settings index field="fontcolor" label="Text color" default="#000000" />
            <label>
                {tr("Outline width in points")}
                <input type="text" inputmode="decimal" placeholder=tr("Default")
                    aria-label=crate::i18n::ui(format!("Outline width in points for node {}", index + 1))
                    prop:value=move || settings.with(|diagram| diagram.members.get(index)
                        .map(|node| node.appearance.width.clone()).unwrap_or_default())
                    on:input=move |event| settings.update(|diagram| {
                        if let Some(node) = diagram.members.get_mut(index) {
                            node.appearance.width = event_target_value(&event);
                        }
                    }) />
            </label>
        </details>
    }
}

#[component]
fn GraphNodeColor(
    settings: RwSignal<Diagram>, index: usize, field: &'static str, label: &'static str,
    default: &'static str,
) -> impl IntoView {
    fn value<'a>(appearance: &'a mut crate::diagram_node::Appearance, field: &str) -> &'a mut String {
        match field {
            "color" => &mut appearance.outline,
            "fillcolor" => &mut appearance.fill,
            _ => &mut appearance.text,
        }
    }
    let current = Memo::new(move |_| settings.with(|diagram| diagram.members.get(index).map(|node| {
        match field {
            "color" => node.appearance.outline.clone(),
            "fillcolor" => node.appearance.fill.clone(),
            _ => node.appearance.text.clone(),
        }
    }).unwrap_or_default()));
    view! {
        <label>
            {ui(label)}
            <input type="color" aria-label=crate::i18n::ui(format!("{label} for node {}", index + 1))
                prop:value=move || current.with(|color| if color.is_empty() { default.to_owned() } else { color.clone() })
                on:input=move |event| settings.update(|diagram| {
                    if let Some(node) = diagram.members.get_mut(index) {
                        *value(&mut node.appearance, field) = event_target_value(&event);
                    }
                }) />
        </label>
        <button type="button" class="button" aria-label=crate::i18n::ui(format!("Reset {label} for node {}", index + 1))
            disabled=move || current.with(String::is_empty)
            on:click=move |_| settings.update(|diagram| {
                if let Some(node) = diagram.members.get_mut(index) {
                    value(&mut node.appearance, field).clear();
                }
            })>
            {tr("Default")}
        </button>
    }
}

#[component]
fn Endpoint(
    settings: RwSignal<Diagram>,
    index: usize,
    graph: bool,
    sending: bool,
) -> impl IntoView {
    let (label, connection, member) = match (graph, sending) {
        (true, true) => ("From", "arrow", "Node"),
        (true, false) => ("To", "arrow", "Node"),
        (false, true) => ("Sender", "message", "Participant"),
        (false, false) => ("Recipient", "message", "Participant"),
    };
    let name = format!("{label} for {connection} {}", index + 1);
    view! {
        <label>
            {ui(label)}
            <select aria-label=ui(name)
                on:change=move |event| {
                    let Ok(participant) = event_target_value(&event).parse() else { return };
                    settings.update(|value| {
                        if let Some(message) = value.connections.get_mut(index) {
                            if sending {
                                message.from = participant;
                                message.from_field = None;
                            } else {
                                message.to = participant;
                                message.to_field = None;
                            }
                        }
                    });
                }>
                {move || settings.with(|value| {
                    let selected = value.connections.get(index)
                        .map(|message| if sending { message.from } else { message.to });
                    value.members.iter().enumerate().map(|(participant, node)| {
                        let name = if node.name.trim().is_empty() {
                            format!("{member} {}", participant + 1)
                        } else { node.name.clone() };
                        view! { <option value=participant.to_string() selected=selected == Some(participant)>{name}</option> }
                    }).collect_view()
                })}
            </select>
        </label>
        {move || settings.with(|diagram| {
            if !graph { return None; }
            let edge = diagram.connections.get(index)?;
            let (node, selected) = if sending { (edge.from, edge.from_field) } else { (edge.to, edge.to_field) };
            let member = diagram.members.get(node)?;
            if !member.shape.is_record() { return None; }
            let choices = std::iter::once(&member.name)
                .chain(&member.record.fields)
                .enumerate()
                .map(|(position, text)| {
                    let caption = if position == 0 {
                        format!("Name — {text}")
                    } else {
                        format!("Field {position} — {text}")
                    };
                    view! { <option value=position.to_string() selected=selected == Some(position)>{ui(caption)}</option> }
                }).collect_view();
            Some(view! {
                <label>
                    {crate::i18n::ui(format!("{label} field for arrow {}", index + 1))}
                    <select on:change=move |event| {
                        let position = event_target_value(&event).parse::<usize>().ok();
                        settings.update(|diagram| diagram.set_endpoint_field(index, sending, position));
                    }>
                        <option value="" selected=selected.is_none()>{tr("Whole node")}</option>
                        {choices}
                    </select>
                </label>
            })
        })}
    }
}
