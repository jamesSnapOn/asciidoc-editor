# Font Awesome Free 5.15.1

The canvas embeds the Solid, Regular, and Brands font faces that ship with `prawn-icon` 3.0.0, used by the pinned Asciidoctor PDF publisher. Each face identifies itself as Font Awesome 5.15.1 in its font metadata and carries the embedded `Copyright (c) Font Awesome` notice. The font license and the distribution notice ship with the application. [Font Awesome 5.15.1](https://github.com/FortAwesome/Font-Awesome/releases/tag/5.15.1) · [SIL Open Font License 1.1](https://openfontlicense.org/open-font-license-official-text/)

| File | SHA-256 |
| --- | --- |
| `fa-brands.ttf` | `404d6083193e569bc5c28c7b1bc0e13ece80c6e0f5a50ad8e9633f48f3c09155` |
| `fa-regular.ttf` | `5e811f0b32d488b9a183b77cfc7ac1ef44b3ea7aaed014e83975dfe597d221f6` |
| `fa-solid.ttf` | `2caded242c04139761742fe0cda7f6592df1b6686857532c8a7c2e2536b976e4` |
| `fa-legacy-mapping.yml` | `50ccb19079b739c980d165afb61d79f3a942b7239d6f29da9d3627bc5a6de67c` |

`glyphs.tsv` records the 1,609 canonical glyph names and codepoints present in the fonts' `post` and `cmap` tables. Regenerate it with `python3 tools/fontawesome-glyph-map.py assets/font-awesome > assets/font-awesome/glyphs.tsv`. [TrueType `post` table](https://developer.apple.com/fonts/TrueType-Reference-Manual/RM06/Chap6post.html)

`fa-legacy-mapping.yml` is the unmodified map from `data/fonts/` in the pinned Asciidoctor PDF 2.3.28 gem. Its original MIT license ships with the application as `ASCIIDOCTOR-PDF-LICENSE.txt`. [Asciidoctor PDF gem](https://rubygems.org/gems/asciidoctor-pdf/versions/2.3.28)

## Foundation Icons 3.0 and PaymentFont 1.2.5

The other two font faces supported by the pinned publisher are byte-identical to their release archives. Foundation Icons carries ZURB's 2013 MIT notice. PaymentFont carries Alexander Manfred Pöllmann's embedded copyright and SIL OFL 1.1 notice. The original MIT license for PaymentFont's CSS also covers the glyph map derived from that CSS. These notices ship with the application. [Foundation Icons release](https://zurb.com/playground/foundation-icon-fonts-3) · [PaymentFont license](https://github.com/AlexanderPoellmann/PaymentFont#license)

| File | SHA-256 |
| --- | --- |
| `foundation-icons.ttf` | `7e1dd03dd4ce90b658052554cd7459df16716717389a552fa4c6d56a5f8933e6` |
| `paymentfont-webfont.ttf` | `03eb1d6b2b330ea611766452bdc66c9236ab695e80e43af1e6609250b8cc09e9` |

The 283 Foundation names and 116 PaymentFont names in the release CSS match the pinned publisher's maps. The codepoints all have glyphs in the bundled TrueType fonts. To regenerate the maps from those release files, run `python3 tools/css-icon-glyph-map.py fi foundation-icons.css > assets/foundation-icons/glyphs.tsv` and `python3 tools/css-icon-glyph-map.py pf paymentfont.css > assets/paymentfont/glyphs.tsv`.
