# Local changes to adocers-typst 0.3.2

This copy comes from the published Rust crate by Alexander Thaller.
See LICENSE-APACHE and LICENSE-MIT. The upstream project is
[adocers](https://github.com/AlexanderThaller/adocers).

The experimental publisher uses `project_markup` to separate the preamble,
body, assets and missing pictures. The caller can suppress the title on
a custom cover and supply a project root for canonical file checks. Inline
images use decoded HTML paths. AsciiDoc table cells retain their child
blocks. The project renderer preserves relative column widths, marks book
chapter and preamble boundaries and suppresses redundant page breaks.

The editor supplies its parser through the adapter's Cargo patch. The
adapter owns page design, project path resolution and PDF compilation.
Keep the upstream licenses and review these differences on upgrade.
