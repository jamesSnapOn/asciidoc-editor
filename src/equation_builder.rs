//! A shared visual expression tree for inline and display math. Only recognize
//! syntax we can put back exactly. Imported notation remains available as-is.
use crate::i18n::{tr, ui};
use crate::equation_edit::EquationNotation;
use leptos::prelude::*;

struct Operation {
    label: &'static str,
    slots: &'static [&'static str],
    ascii: &'static str,
    tex: &'static str,
    math: &'static str,
}

const OPS: &[Operation] = &[
    Operation {
        label: "Value",
        slots: &[],
        ascii: "",
        tex: "",
        math: "",
    },
    Operation {
        label: "Fraction",
        slots: &["Numerator", "Denominator"],
        ascii: "(?)/(?)",
        tex: r"\frac{?}{?}",
        math: "<mfrac>??</mfrac>",
    },
    Operation {
        label: "Square root",
        slots: &["Under the root"],
        ascii: "sqrt(?)",
        tex: r"\sqrt{?}",
        math: "<msqrt>?</msqrt>",
    },
    Operation {
        label: "Power",
        slots: &["Base", "Exponent"],
        ascii: "(?)^(?)",
        tex: "{?}^{?}",
        math: "<msup>??</msup>",
    },
    Operation {
        label: "Subscript",
        slots: &["Base", "Index"],
        ascii: "(?)_(?)",
        tex: "{?}_{?}",
        math: "<msub>??</msub>",
    },
    Operation {
        label: "Addition",
        slots: &["First term", "Second term"],
        ascii: "(?)+(?)",
        tex: "(?)+(?)",
        math: "<mrow>?<mo>+</mo>?</mrow>",
    },
    Operation {
        label: "Subtraction",
        slots: &["First term", "Second term"],
        ascii: "(?)-(?)",
        tex: "(?)-(?)",
        math: "<mrow>?<mo>−</mo>?</mrow>",
    },
    Operation {
        label: "Multiplication",
        slots: &["First factor", "Second factor"],
        ascii: "(?)*(?)",
        tex: r"(?)\cdot(?)",
        math: "<mrow>?<mo>⋅</mo>?</mrow>",
    },
    Operation {
        label: "Equality",
        slots: &["Left side", "Right side"],
        ascii: "(?)=(?)",
        tex: "(?)=(?)",
        math: "<mrow>?<mo>=</mo>?</mrow>",
    },
    Operation {
        label: "Less than",
        slots: &["Left side", "Right side"],
        ascii: "(?)<(?)",
        tex: "(?)<(?)",
        math: "<mrow>?<mo>&lt;</mo>?</mrow>",
    },
    Operation {
        label: "Greater than",
        slots: &["Left side", "Right side"],
        ascii: "(?)>(?)",
        tex: "(?)>(?)",
        math: "<mrow>?<mo>&gt;</mo>?</mrow>",
    },
    Operation {
        label: "Absolute value",
        slots: &["Quantity"],
        ascii: "abs(?)",
        tex: r"\left|{?}\right|",
        math: "<mrow><mo>|</mo>?<mo>|</mo></mrow>",
    },
    Operation {
        label: "Sine",
        slots: &["Angle"],
        ascii: "sin(?)",
        tex: r"\sin(?)",
        math: "<mrow><mi>sin</mi><mo>(</mo>?<mo>)</mo></mrow>",
    },
    Operation {
        label: "Cosine",
        slots: &["Angle"],
        ascii: "cos(?)",
        tex: r"\cos(?)",
        math: "<mrow><mi>cos</mi><mo>(</mo>?<mo>)</mo></mrow>",
    },
    Operation {
        label: "Tangent",
        slots: &["Angle"],
        ascii: "tan(?)",
        tex: r"\tan(?)",
        math: "<mrow><mi>tan</mi><mo>(</mo>?<mo>)</mo></mrow>",
    },
];

impl Operation {
    fn pattern(&self, notation: EquationNotation) -> &'static str {
        if notation == EquationNotation::LaTeX {
            self.tex
        } else {
            self.ascii
        }
    }
}

#[derive(Default, Debug, PartialEq, Clone)]
struct Expr {
    kind: usize,
    value: String,
    parts: Vec<Expr>,
}

impl Expr {
    fn read(text: &str, notation: EquationNotation, depth: usize) -> Option<Self> {
        if text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | ',' | '+' | '-' | ' '))
        {
            return Some(Self {
                value: text.into(),
                ..Self::default()
            });
        }
        // Each operator encloses every operand in braces or parentheses.
        // Match all delimiters before descending, even for nested fractions.
        if depth >= 64 {
            return None;
        }
        'operator: for (kind, op) in OPS.iter().enumerate().skip(1) {
            let mut chunks = op.pattern(notation).split('?');
            let Some(mut tail) = text.strip_prefix(chunks.next()?) else {
                continue;
            };
            let mut slots = Vec::new();
            for suffix in chunks {
                let mut level = 0usize;
                let end = tail.char_indices().find_map(|(i, c)| {
                    match c {
                        '(' | '{' => level += 1,
                        ')' | '}' if level == 0 => return Some(i),
                        ')' | '}' => level -= 1,
                        _ => {}
                    }
                    None
                });
                let Some(i) = end else { continue 'operator };
                slots.push(&tail[..i]);
                let Some(rest) = tail[i..].strip_prefix(suffix) else {
                    continue 'operator;
                };
                tail = rest;
            }
            if tail.is_empty() {
                let parts = slots
                    .into_iter()
                    .map(|x| Self::read(x, notation, depth + 1))
                    .collect::<Option<_>>()?;
                return Some(Self {
                    kind,
                    value: String::new(),
                    parts,
                });
            }
        }
        None
    }

    fn set_kind(&mut self, kind: usize) {
        if kind == self.kind {
            return;
        }
        let count = OPS[kind].slots.len();
        if self.kind == 0 && !self.value.is_empty() {
            self.parts = vec![std::mem::take(self)];
        } else if count == 0 {
            self.value = self
                .parts
                .first()
                .map(|part| part.value.clone())
                .unwrap_or_default();
        }
        self.parts.resize_with(count, Self::default);
        self.kind = kind;
    }

    fn at(&mut self, path: &[usize]) -> &mut Self {
        let mut node = self;
        for &i in path {
            node = &mut node.parts[i];
        }
        node
    }

    // Only the fixed templates contain markup. The value comes from an
    // input and must remain plain text, including during invalid edits.
    fn format(&self, notation: Option<EquationNotation>) -> String {
        if self.kind == 0 {
            if notation.is_some() {
                return self.value.clone();
            }
            let safe = self
                .value
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            return if safe.is_empty() {
                "<mo>□</mo>".into()
            } else if self.value.parse::<f64>().is_ok() {
                format!("<mn>{safe}</mn>")
            } else {
                format!("<mi>{safe}</mi>")
            };
        }
        let op = &OPS[self.kind];
        let pattern = notation.map_or(op.math, |n| op.pattern(n));
        let mut chunks = pattern.split('?');
        let mut result = String::from(chunks.next().unwrap_or_default());
        for (i, (part, suffix)) in self.parts.iter().zip(chunks).enumerate() {
            let rendered = part.format(notation);
            let parentheses = notation.is_none() && (5..=10).contains(&self.kind)
                || notation.is_none() && matches!(self.kind, 3 | 4) && i == 0 && part.kind != 0;
            if parentheses {
                result.push_str(&format!("<mrow><mo>(</mo>{rendered}<mo>)</mo></mrow>"));
            } else {
                result.push_str(&rendered);
            }
            result.push_str(suffix);
        }
        result
    }
}

#[component]
pub(crate) fn EquationBuilder(
    expression: Signal<String>,
    notation: Memo<EquationNotation>,
    update: Callback<String>,
) -> impl IntoView {
    let tree = RwSignal::new(Expr::default());
    let active = RwSignal::new(false);
    let structure = RwSignal::new(0usize);
    let parse =
        move || expression.with_untracked(|text| Expr::read(text, notation.get_untracked(), 0));
    let publish =
        move || update.run(tree.with_untracked(|root| root.format(Some(notation.get_untracked()))));
    Effect::new(move |_| {
        notation.track();
        if active.get_untracked() {
            publish();
        }
    });
    let toggle = move |_| {
        if !active.get_untracked() {
            tree.set(parse().unwrap_or_default());
            publish();
        }
        active.update(|open| *open = !*open);
    };
    view! {
        <button type="button" class="button" aria-expanded=move || active.get().to_string() on:click=toggle>
            {move || if active.get() { "Use notation" }
                else if expression.with(|text| Expr::read(text, notation.get(),0).is_some()) { "Build visually" }
                else { "Build a replacement" }}
        </button>
        <Show when=move || active.get()>
            <div class="equation-builder" role="group" aria-label=tr("Visual equation")>
                <div class="equation-sample" aria-label=tr("Equation preview")
                    inner_html=move || tree.with(|e| format!("<math display=\"block\">{}</math>",e.format(None))) />
                <div class="equation-fields">
                    {move || {
                        structure.track();
                        let mut inputs = Vec::new();
                        let mut rows = vec![("Expression", Vec::<usize>::new(),tree.get_untracked())];
                        while let Some((label, path, node)) = rows.pop() {
                            let op = &OPS[node.kind];
                            for (i,child) in node.parts.into_iter().enumerate().rev() {
                                let mut next = path.clone();
                                next.push(i);
                                rows.push((op.slots[i],next,child));
                            }
                            let change = path.clone();
                            let shape = format!("{label} type");
                            let indent = format!("{}rem", path.len().min(8));
                            inputs.push(view! {
                                <div class="equation-row" style:margin-left=indent>
                                    <label>{ui(label)}
                                        <select aria-label=ui(shape) on:change=move |event| {
                                            let Ok(index) = event_target_value(&event).parse::<usize>() else {return;};
                                            if index >= OPS.len() {return;}
                                            tree.update(|e| e.at(&change).set_kind(index));
                                            structure.update(|v| *v+=1);
                                            publish();
                                        }>
                                            {OPS.iter().enumerate().map(|(i,op)| view! {
                                                <option value=i.to_string() selected=i==node.kind>{ui(op.label)}</option>
                                            }).collect_view()}
                                        </select>
                                    </label>
                                    {(node.kind==0).then(|| view! {
                                        <input aria-label=ui(label) type="text" required pattern=r"[\p{L}\p{N}.,+\- ]*"
                                            title=tr("Enter a number or a variable. Use the type menu to nest an operation.")
                                            placeholder=tr("Number or variable") prop:value=node.value
                                            on:input=move |event| {
                                                tree.update(|e| e.at(&path).value=event_target_value(&event));
                                                publish();
                                            } />
                                    })}
                                </div>
                            });
                        }
                        inputs.collect_view()
                    }}
                </div>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_expressions_reopen_in_either_notation() {
        for notation in [EquationNotation::AsciiMath, EquationNotation::LaTeX] {
            for i in 1..OPS.len() {
                let mut e = Expr::default();
                e.set_kind(i);
                e.parts[0].set_kind(1);
                e.parts[0].parts[0].value = "x".into();
                e.parts[0].parts[1].value = "2".into();
                let text = e.format(Some(notation));
                assert_eq!(Expr::read(&text, notation, 0), Some(e), "{text}");
            }
        }
    }
    #[test]
    fn unsupported_notation_is_not_interpreted_as_a_value_or_html() {
        assert!(Expr::read(r"\sum_{a=0}^b a", EquationNotation::LaTeX, 0).is_none());
        let e = Expr {
            value: "<img>".into(),
            ..Default::default()
        };
        assert!(!e.format(None).contains("<img>"));
    }
}
