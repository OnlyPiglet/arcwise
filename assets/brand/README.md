# Arcwise Brand

## Name

**Arcwise** combines two product promises:

- **Arc**: every output is connected to its producing events and evidence through a queryable lineage graph.
- **Wise**: experts compose versioned models, tools, skills, policies, memory, and output contracts into deliberate professional workflows.

The short positioning line is: **Expert work, evidence attached.**

The name is a working product name until trademark and domain clearance are complete.

## Icon: Provenance Core

The primary icon shows three independently identifiable source paths entering a faceted expert core. One result leaves the core and terminates at a published-artifact node. This encodes the product workflow directly: inspectable inputs, explicit expert synthesis, and a traceable output.

The source paths remain visually distinct until they reach the core. The core keeps a visible evidence aperture, communicating that expert judgment can be inspected rather than treated as an opaque answer.

## Product Palette

The mineral colorway is the canonical Arcwise palette for the icon and product UI:

- Mineral white `#F3F6F2`: an inspectable document and research workspace.
- Trace green `#168F7C`, sage `#70AE9E`, and source blue `#3F78A8`: independently identifiable lineage paths.
- Expert coral `#E85D4A`: deliberate synthesis and decisions requiring attention.
- Published ink `#1B2D33`: the stable result emitted by the expert core.

Apply colors by meaning, not decoration:

- Use mineral white for product-owned content canvases and document surfaces. Native sidebar, toolbar, inspector, sheet, and popover materials remain system-controlled.
- Use published ink for primary text, stable artifacts, and final-output paths.
- Use trace green for origin, lineage, active trace selection, and successful provenance coverage.
- Use source blue for external sources, evidence links, and source-preview affordances.
- Use sage for secondary lineage and supporting relationships, never as low-contrast body text.
- Use expert coral for the active Expert/ExpertTeam, synthesis points, and decisions requiring attention. It is not a generic background or substitute for system error red.
- Keep large surfaces neutral. Do not wash the interface in teal, blue, or coral, and do not introduce decorative gradients.
- All text and interactive states must meet platform contrast requirements, including Increase Contrast and Reduce Transparency.

### Interface Color Roles

Color is managed by semantic role. UI code must consume named tokens from one
shared theme definition; feature views must not introduce raw RGB values or
local color aliases. The values below define the canonical light appearance.
Arcwise does not define a separate dark brand palette; system-owned materials
continue to follow macOS appearance and accessibility settings.

| Token | Light value | Required use |
| --- | --- | --- |
| `canvas.product` | `#F3F6F2` mineral white | Product-owned article, artifact, transcript, evidence, and empty-state canvases |
| `text.primary` | `#1B2D33` published ink | Titles, body text, selected content, and final artifacts |
| `text.secondary` | `#4F5D61` | Metadata, supporting labels, timestamps, and descriptions |
| `text.tertiary` | `#657174` | Nonessential labels only; never body text or the sole carrier of state |
| `separator.subtle` | `#CDD5D2` | Dividers and non-text boundaries; never text or an information-bearing mark by itself |
| `trace.accent` | `#168F7C` trace green | Lineage paths, trace icons, and provenance coverage marks |
| `trace.text` | `#0C6659` | Trace links and small trace labels on mineral white |
| `relation.accent` | `#70AE9E` sage | Secondary relationship paths and supporting graph marks; never text |
| `source.accent` | `#3F78A8` source blue | Evidence icons, source markers, and larger evidence accents |
| `source.text` | `#285E89` | Evidence links and small source labels on mineral white |
| `expert.accent` | `#E85D4A` expert coral | Synthesis nodes, expert presence, and attention accents |
| `expert.text` | `#B83E32` | Expert or synthesis labels on mineral white |

The neutral text tokens have WCAG contrast ratios of 13.11:1, 6.28:1, and
4.63:1 respectively against mineral white. The semantic text variants
`trace.text`, `source.text`, and `expert.text` all exceed 5:1 against mineral
white. The brighter accent variants do not all pass normal-text contrast and
must not be used for small text.

Surface ownership follows macOS conventions:

- Sidebar, toolbar, inspector, popover, menu, sheet, and window chrome use the
  native material and system background appropriate to the control. Do not
  paint them mineral white or add custom translucent layers.
- Native selection, keyboard focus, hover, pressed, disabled, error, warning,
  and success states use the system semantic colors. Brand colors never
  replace these platform states.
- A custom product-owned row may use a neutral selection fill derived from the
  system selection material, but selected text remains `text.primary` and the
  row must also expose the native accessibility selection state. Do not use
  trace green, source blue, or expert coral as a generic selected-row color.
- Disabled content keeps the same font role and uses the platform disabled
  foreground style. Do not hard-code pale gray text; verify contrast under
  Increase Contrast and Reduce Transparency.
- Trace, source, and expert colors identify different domain meanings. They
  are never interchangeable decoration and never the only indication of a
  state; pair them with text, shape, or an icon.

Mixed Chinese/Latin content uses the same foreground token within a semantic
span. Links use the appropriate semantic text token plus native link behavior;
do not introduce a fourth generic blue. Final published content remains
published ink unless an inline range has an explicit trace, source, or expert
interaction state.

## Typography

Arcwise uses **Source Han Sans SC (思源黑体 SC)** as the single sans-serif
family across every product-owned surface: app title, navigation, sidebar,
project and task rows, toolbar and control labels, forms, metadata, status,
reading content, and exported documents. Its open shapes, even rhythm, and
restrained stroke contrast match the clear contemporary Chinese sans-serif
direction used by the product. Use the Regular weight for body copy and Medium
or Semibold for emphasis; do not simulate bold or apply condensed tracking to
Chinese text.

Source Han Sans and its technical companion **Source Han Mono** are published
by Adobe under the **SIL Open Font License 1.1**. Only obtain font files and
their license text from Adobe's official `adobe-fonts/source-han-sans` and
`adobe-fonts/source-han-mono` release repositories. Any distributed font
binary must retain the upstream copyright and license notices. Do not download
fonts from third-party font sites, depend on a runtime CDN, rename a modified
font without checking the OFL reserved-name requirements, or treat "free to
download" as permission to redistribute.

Typography ownership follows the rendering boundary:

- All text whose label is supplied and rendered by Arcwise uses Source Han Sans
  SC, while retaining the size and accessibility behavior of its SwiftUI
  semantic role. This includes text inside native SwiftUI controls when the
  public control API supports a custom label font.
- Code, identifiers, hashes, logs, and aligned technical values use Source Han
  Mono. This is the only product-owned family exception.
- Text owned and rendered by macOS, including the menu bar, standard system
  dialogs, permission prompts, Services, and system file panels, keeps the
  system font. Arcwise must not copy, bundle, or imitate Apple's font files.
- If either Arcwise font asset is absent or cannot be registered, client startup
  or the affected export must fail with a typed, observable configuration
  error. Do not silently substitute a different family.
- TUI output uses the user's terminal font. Arcwise does not override it.
- Latin text uses the same selected Source Han family as the surrounding
  Chinese text so mixed-language labels remain visually coherent.

Set body copy by semantic role rather than fixed appearance. The default
reading target is 16 pt with approximately 1.55 line height for document-like
canvases; compact operational surfaces may use the platform body metrics.
Respect Dynamic Type-equivalent accessibility sizing, Increase Contrast, and
the user's content-size preference. Never reduce Chinese body copy below 13 pt
to make a layout fit.

### Interface Type Roles

Use these semantic roles across the macOS client. Point sizes are reference
targets for visual review, not replacements for SwiftUI semantic styles or the
user's accessibility settings.

| Interface content | Family and semantic direction | Reference appearance |
| --- | --- | --- |
| App/product title | Source Han Sans SC + title/headline metrics | 15-17 pt, Semibold |
| Primary sidebar navigation | Source Han Sans SC + body metrics | 14-15 pt, Medium |
| Sidebar section label | Source Han Sans SC + caption metrics | 11-12 pt, Semibold |
| Project/workspace name | Source Han Sans SC + body metrics | 13-14 pt, Medium |
| Task/thread title | Source Han Sans SC + body metrics | 13-14 pt, Regular; Semibold only when selected or unread |
| Toolbar, tabs, buttons, and form labels | Source Han Sans SC + matching control metrics | system-managed size |
| Metadata, counts, and status | Source Han Sans SC + caption metrics | 11-12 pt, Regular or Medium |
| Disabled and empty-state labels | Source Han Sans SC + same metrics as enabled content | express state with system foreground style, not a thinner or smaller font |
| Product-owned Chinese reading content | Source Han Sans SC | 16 pt, Regular, approximately 1.55 line height |
| Reading headings | Source Han Sans SC | semantic heading scale, Medium or Semibold |
| Code, identifiers, hashes, logs, and technical timestamps | Source Han Mono | semantic size matching its surrounding role |

Do not mix the system font into individual product-owned rows or controls. Apply
the family at the shared scene or design-system typography layer, then override
only the semantic size and weight per role. The only inline family transition
inside product content is from Source Han Sans SC to Source Han Mono for code
or aligned technical values.

Font weight must communicate hierarchy rather than compensate for low
contrast. Section labels and disabled items still need to pass the applicable
WCAG contrast requirement against their actual material or canvas. Selection
must not rely on bold weight alone; preserve the native selection background
and accessibility state.

Sidebar and list text must remain inside its allocated column. Prefer a single
line with tail truncation and an accessible full-title label or tooltip for
project and task names. Never clip glyphs, reduce the font below the role's
minimum, compress Chinese tracking, or allow a long mixed Chinese/Latin title
to force horizontal overflow.

### Font Asset Gate

Before any font is added to a distributable target, record its exact family,
version, upstream release URL, license identifier, bundled files, supported
scripts, and checksum in the client repository. Ship the upstream license and
copyright notices beside the asset. CI must fail when a bundled font lacks this
record or when the checked-in binary does not match its recorded checksum.

Use [arcwise-icon-v3.svg](arcwise-icon-v3.svg) as the single editable master. Its 1024 px export is [arcwise-icon-v3-1024.png](arcwise-icon-v3-1024.png). Historical explorations are intentionally excluded from the product repository so they cannot be mistaken for alternate identities.

Future platform icon sets must be generated from the current SVG so the mark remains the single source of truth. Do not add text, robot imagery, sparkle motifs, or decorative gradients to the mark.
