# Kadr design audit

## Approved direction

- **Product.** A Windows 11 instrument that checks what is limiting Fortnite and makes supported system changes reversible.
- **Character.** Exact, calm, direct.
- **World.** A test bench: graphite surfaces, performance readouts and a lab log, not a game launcher.
- **Moments.** A before/after frame-time trace and a regional ping ladder, drawn only from measurements when those collectors are available.
- **Signature.** A monospaced `before → after` readout for an actual change, never an invented performance prediction.

Method: [unslop](https://github.com/heydamir/unslop) by Damir Sokolovsky, CC BY 4.0. Direction approved in spec §9. Landing, image generation and story video are out of scope.

## Audit baseline

The original P1 shell was a name and status sentence with browser defaults: no navigation, aligned readouts or usable workflow. It contained no glow, emoji or gradient to remove. Audit the actual desktop screens in both themes and languages, not this baseline alone.

## Signs audit and nine passes

| Pass | Decision and evidence |
| --- | --- |
| 1. Spacing | Replaced browser spacing with a 4 px rhythm. Catalog columns, nav icons, action gaps and panel gutters share fixed spacing rules. A CSS test checks padding, margins and gaps. |
| 2. Color | Neutral dark and light ramps, three text roles and one cool blue for current location, focus and links. Muted green, amber and red communicate risk or findings, never only via color. Removed the selection shadow; the row now has a distinct surface and outline. Automated thresholds: 4.5:1 for text and 3:1 for control edges/mark. |
| 3. Icons | Lucide at 16 px and 1.5 stroke; no ornamental or animated glyphs. The independent 28 px flat brand mark is not a control icon. Final app icon is P9. |
| 4. Copy | No greetings, hype, score, exclamation marks or invented sample data. Each finding has evidence and explanation or a manual action where available. EN and RU keys are tested side by side, including text-report copy. |
| 5. Type | Locally bundled IBM Plex Sans 400/500 and Mono 400, Latin and Cyrillic subsets only. Mono readouts and dated, localized comparisons use a consistent decimal format. |
| 6. Layout | 240 px sidebar, left-aligned check work area and an actual list of checks, not a decorative hero. After scanning, data takes over. Catalog wraps at narrow widths without cutting status or controls; no horizontal overflow at tested sizes. |
| 7. Details | 8 px controls in 16 px preference panel, stepped ledger corners, separate current/selected/focused states. Native dialog prevents focus wandering; keyboard skip link lands in main. |
| 8. Visuals | Readouts, status groups and the real `before → after` pair are the visuals. No manufactured ping ladder or frame trace. The signature graph moments are deferred to P6 and P8. |
| 9. Motion | Review dialog uses one 180 ms opacity/transform entry. Button press is a 140 ms transform. No looping motion, animation of layout, or animation with reduced motion. |

## Checklist

- [x] Approved direction written; layout and copy refer to Fortnite settings, Windows facts and verified changes.
- [x] Four-pixel spacing, aligned icon/name/value columns, explicit selected and focus states.
- [x] Three text roles, one accent, contrast checked in each theme; no gradients, glows, blobs, emoji or shadows.
- [x] One icon set, controlled scale and stroke; local normal-weight type, tabular and localized numbers.
- [x] Short labels without terminal punctuation or exclamations, no greeting or unsupported gain claim.
- [x] Shared control radius, stepped child radii, recognizable headers and row states.
- [x] First screen is a working diagnostic entry with a checklist; no marketing hero or fake product preview.
- [x] One easing curve, no loops, reduced-motion support.
- Not applicable: Arabic/Hebrew or CJK locale support. English and Russian set `lang` at the root.
- Deferred checks: Windows title-bar paint/restart behavior and full interaction on real Windows 11, real data charts, final app icon and the §10 startup/idle/analysis/installer measurements. Playwright cannot validate these.

## Evidence

Each set includes Overview, FPS, Ping, Benchmark, History, Settings, About and Review. Captures are from the Vite production build in Chromium with mocked IPC at 1240 × 820; no native Windows configuration was changed. Run `cd ui && npm run build && KADR_CAPTURE=1 npm run test:e2e` to regenerate them.

| Language | Dark | Light |
| --- | --- | --- |
| English | [Overview](screenshots/en-dark-overview.png) · [FPS](screenshots/en-dark-fps.png) · [Review](screenshots/en-dark-review.png) | [Overview](screenshots/en-light-overview.png) · [FPS](screenshots/en-light-fps.png) · [Review](screenshots/en-light-review.png) |
| Russian | [Overview](screenshots/ru-dark-overview.png) · [FPS](screenshots/ru-dark-fps.png) · [Review](screenshots/ru-dark-review.png) | [Overview](screenshots/ru-light-overview.png) · [FPS](screenshots/ru-light-fps.png) · [Review](screenshots/ru-light-review.png) |

## P6 — filled Ping screen

P5's Ping surface was a placeholder, not a measurement. Keep the same graphite instrument bench and let one result carry the accent, rather than filling separate stat cards with decoration.

1. Spacing: 4 px rhythm, consistent ladder row padding, compact link facts.
2. Color: graphite surfaces in both themes, blue only for the recommended result; actual symptoms use the existing caution treatment.
3. Icons: no new glyphs needed; keep Lucide for sidebar navigation.
4. Copy: separate the action that contacts Epic from the test of the local gateway. Distinguish DNS failure, no replies and unavailable data in both locales; separate ICMP from in-match latency.
5. Type: existing Plex Sans hierarchy, Plex Mono with localized values and units.
6. Layout: actions first, local readings in a compact panel, one full-width ladder; information remains readable without its visual scale.
7. Details: named sections and keyboard actions, live completion count, aligned metric labels, and explicit loss/recommendation states.
8. Visuals: a single zero-based linear comparison anchored to measured means, no synthetic trace in the shipping UI.
9. Motion: bars and ordering update on arriving rows; no animated layout, no loops.

Checklist: same theme and spacing lint; same type, controls and focus. Fixture screenshots `*-ping-epic.png` and `*-ping-local.png` exercise real UI states with synthetic IPC in EN/RU and dark/light. The Windows-native WebView is not represented by these fixtures.
