# Splat design system

The [product brief](ux-intent.md) describes what the DM needs. This document sets the rules for
layout and interaction. In the GPUI app, `src/gui/` draws the theme and kit, and `src/design/` holds the tokens,
the plain-data parts (messages, kept results, the save row) and the lint ([Widgets](#widgets)). Tokens are the
only source of colour, size and type. A lint test (`src/design/lint.rs`) keeps other code from adding raw
values.

The area sections after Widgets state rules by what the DM sees. Some of them still name a widget part that is
no longer in the code (for example `TitleLine`, `ScrollColumn`, `Footer::pane`,
`reveal::jump`, `ActionLine`, `PaneColumns`). Read such a name as the role it had: the rule is the behaviour,
and [Widgets](#widgets) says which kit part draws it now.

## Art direction: a working ledger, at night

A DM keeps a ledger for hours in a dim room. The screen must feel like a well-set page and a confident tool.
It is not a dashboard, and it is not parchment.

- **Warm dark, one theme.** The app forces `ThemePreference::Dark`. All neutrals lean warm (hue about 35°).
  The page is `#1B1815`, not black. Text is paper `#E9E1D3`, not white. There are no large bright areas.
- **One accent: blue-black ink, inverted (`#A9BDE6`).** Most state colours are warm or earthy (HP damage,
  warnings, conflicts). Temporary HP and concentration are cool, and they are told apart from the accent by
  shape and word. The party's side mark is a warm neutral, so that it is not read as the accent. The accent
  marks the current turn, the primary action, focus, and links. It is not decoration.
- **Hierarchy from type, spacing and hairlines.** Surfaces carry meaning only: the rail is recessed
  (navigation), a well is an input, a raised layer floats above the page. No cards around everything, and no
  pill badges. A status is an icon, a word, and a colour.
- **Keep repeated elements quiet.** Give ordinary rows, values and actions regular type.
  Use weight to draw attention to the subject, the current turn and lost HP. Keep the same sizes,
  targets and contrast for reading and acting. Use alignment before adding a row rule.
  Keep separators that identify a boundary, such as a column header or an open form.
- **Two voices.** A sans for working UI. A serif for what the books say: entry titles, rules prose, and stat
  blocks. The change of voice tells the DM "this is reference".

## Use the available space

Start with a populated page at 1920 × 1080. The default window is 1200 × 800 and the minimum is
960 × 640. Both are compact layouts. Base the layout on the room in the pane, including when Lookup opens
or the DM moves a splitter. A test window size is never a reason to cap a page.

- With more height, show more complete rows or more of the note being read or edited. Hide
  the scroll bar when the content fits.
- With more width, show more of a table, restore useful columns, put related panes side by side
  or bring frequent actions out of a menu. Choose the change that helps the DM do the task.
- Start at the left edge beside the rail. Keep each group of panes together as it grows.
  Size it from the useful widths of its panes and their gutters. Use spare room for the
  next column or the related sheet before leaving space on the right.
- Keep prose readable and related actions near their subject. Apply a limit to the part that
  needs it. For example, a wide table can use space beyond the prose beside it. Leave space
  free once there is no useful content to show. Document the reason for a fixed or maximum size.

If a larger pane could remove scrolling, cut-off text or a trip to another tab, use that room.
Check width and height separately with [the same content at six sizes](development.md#test-a-layout).

## Type

Fonts are in `assets/fonts/` with their licences. All are OFL, except Hack and Phosphor (MIT). They are static files, one
for each weight and cut. `gui::theme::install` loads them, and the test harness loads only these fonts.

| Face | Use | Why |
|---|---|---|
| IBM Plex Sans (Regular, Medium, SemiBold, Bold) | UI | Tabular digits by default and a plain zero, so numbers read fast and hold their place with no special drawing. `1`, `l` and `I` differ. Holds up at 12 px and from a seated distance |
| Source Serif 4 (Text, Italic, Semibold, Semibold Italic) | Prose | A sturdy text serif with lining tabular digits, so `65 (10d8 + 20)` lines up |
| Source Serif 4 Subhead (Semibold) | Titles | The optical cut for 18 to 28 px |
| Source Serif 4 SmText (Regular, Italic, Semibold, Semibold Italic) | Stat blocks and tables | The optical cut for 13 to 14 px, for the compact table at 1x |
| Hack (`splat_assets::MONO`) | Library editor, code in notes and templates | Source text only. `Type::Mono` |

`design::number` right-aligns ordinary text. HP and initiative hold their place because the font's digits have
one width. Do not paint digits in fixed cells.

**Fallback.** Every UI family falls back to Source Serif 4 for symbols such as `× – — ½ ¼ ¾ ⅓ ⅔`, then
Phosphor. One owner gives them: `theme::font` is the only code that makes a `gpui::Font`. Every text
style comes from it: `TypeExt::ty` and `icon_font` set a role's whole font (`Type::font`, `Type::icons`),
so an element at any root (the window, a hover tip, a drag preview) has them, and a font that code makes
to measure or to draw runs is `Type::font`, so measured words shape as drawn words do. A theme unit test
checks every role's font in its order; the design lint finds a font made by hand anywhere else
(`.font_family(`, a `Font` or `TextStyle` literal, `gpui::font`, empty fallbacks:
`font-without-fallbacks`).

**Scale.** Each role is one `design::Type` value. Do not add sizes outside it.

| Role | Face, size / line | Use |
|---|---|---|
| `Display` | Subhead Semibold 26 / 32 | Entry title, sheet title |
| `Title` | Subhead Semibold 20 / 26 | Page title, current turn |
| `Section` | Subhead Semibold 17 / 23 | Reader section heading |
| `Heading` | UI Medium 14 / 20 | Panel heading and primary action |
| `Body` | UI Regular 14 / 20 | Default UI text |
| `Strong` | UI Medium 14 / 20 | Selected item, destructive action and lost HP |
| `Name` | UI Medium 15 / 20 | Current participant and other prominent names |
| `Small` | UI Regular 12 / 16 | Second line, help, status |
| `Group` | UI Medium 12 / 14 | Sentence-case group heading and its count |
| `Label` | UI Medium 11 / 14, tracked +0.6, capitals | Column heading and compact caption |
| `Numeral` | UI Regular 14 / 20 | AC, initiative and routine HP |
| `NumeralLarge` | UI Bold 18 | Current turn or lost HP at the run’s scale, XP and D&D Beyond roll totals |
| `Round` | UI Bold 18 | The round number in the run header |
| `Prose` | Serif 16 / 24 | Rules text at full width |
| `ProseCompact` | Serif 15 / 22 | Rules text in a side panel |
| `ProseStrong` / `ProseItalic` | As prose | Named actions, emphasis |
| `StatLabel` / `Stat` | SmText 13 / 18 | Stat block rows |
| `Mono` | Monospace 13 | Markdown source |

**Measure.** Lists of rows with actions use `LIST_MEASURE` (880 px), so actions stay near the names.
The encounter and group editors fill their panes and keep row actions beside the facts.
`READER_MEASURE` is 488 px at `Prose`, about 62 characters on average and at most 75 (T6.1). Read-only prose keeps this measure.
Session and World notes, the Notes panel editor, editable Library source and World file repairs fill
the space left by their neighbours. Lookup keeps its reading measure. Every reader starts at the pane’s left edge. In Library, long prose can fill
two reading columns with an `XL` gap. Break at a section or paragraph and keep the columns in
reading order in one scroll area. Stack them when two full measures no longer fit. Keep the
scroll bar next to the last column. The [previous session beside a draft](#preparing-a-session)
uses its resizable column for text. In Library and World, a short table's rules stay within the
reading measure. Give a wide table its natural width up to the pane’s visible right edge.
Lookup and other side readers keep their tables at their own width.

**Prose size.** `prose_type` gives `ProseCompact` in a column narrower than `READER_MEASURE - 60` and `Prose`
otherwise. In a scroll area it measures the column as it is with the scroll bar's lane, whether the bar shows
or not: the size changes the text's length, and so whether the bar shows. If the bar chose the size, a column
near the step would change size and bar on every frame.

**The run has its own scale.** `RunScale` holds a row height and type sizes, and `RunScale::fit(height, width,
rows)` takes the largest that fits with no scrolling.

| Scale | Row | Name | HP / max | AC, initiative | Conditions | Turn word | Roster width |
|---|---|---|---|---|---|---|---|
| `RUN_COMPACT` | 36 | 16 | 20 / 13 | 15 | 14 | 12 | 560 |
| `RUN_REGULAR` | 52 | 18 | 24 / 15 | 16 | 14 | 13 | 640 |
| `RUN_LARGE` | 68 | 22 | 30 / 18 | 19 | 16 | 14 | 760 |

## Colour tokens

`design::colors()` returns the active `Colors`. Names say what a colour means. Each family below maps to
section 6 of the brief. **Colour is never the only signal:** each state also has a word, an icon, or a shape,
and `src/design/tokens.rs` tests the contrast pairs (text 4.5:1; large text and UI 3:1).

| Family | Tokens | Words and shapes that go with them |
|---|---|---|
| Surface | `page rail raised well hover raised_hover selected selected_mark current_row` | Recessed, raised, sunken; `selected_mark` is the bar at a selected row's start; `raised_hover` is a hovered row on the raised surface (a menu's item, a picker's row, a dialog's row). A raised layer's frame (`menu::frame`, `Dialog`, the link picker, a tile's `+` results) sets the surface for the parts inside it (`kit::surface::raised`), and a row reads it (`surface::row_hover(surface::current(cx))`): no row says where it lies |
| Line | `hairline rule field_border` | Decorative rules, and the 3:1 field edge |
| Text | `text muted faint disabled` | Primary, secondary, tertiary |
| Stat block | `stat_heading` | Warm gold for character sheet and live stat block headings. Size and spacing identify each section. |
| Accent | `accent accent_fill accent_hover on_accent focus` | Focus also has a 2 px ring |
| Recording | `recording` | `Recording` with its time and a record icon, in the rail on every page |
| Turn | `turn.current turn.next` | The word `Turn` and a bar; the word `Next` |
| HP | `hp.healthy damaged bloodied zero temp unknown track` | Damaged HP uses the text colour and a part-filled bar; other numbers are tinted by state, with a bar under them, `Bloodied`, a neutral mark with `0 HP` (a skull would be a verdict, and death is the DM's ruling), `+5` with a shield and a strip above the bar, `?` |
| Participant | `participant.absent concentrating condition changed` | `Absent`, `Conc`, each condition by name, a neutral muted pencil and `Changed` |
| Side | `side.party enemies other` | The side name, with a square, a diamond or a circle. No red and green |
| Sync | `sync.off first_read matching pending conflict read_only error` | Icon and word in every case |
| Connection | `connection.connected offline busy` | Icon and word |
| Document | `document.clean unsaved saved invalid external read_only` | Icon and word |
| Result | `result.error warning success info` | `message` adds an icon and a bar |

The colour-distance test keeps changed participants and damaged HP distinct from warning and conflict tokens.

## Space, shape and density

- **Grid:** 4 px. Tokens `XS 4, S 8, M 12, L 16, XL 24, XXL 32`.
- **Radii:** `RADIUS_CONTROL 3`, `RADIUS_LAYER 6`. Nothing is round for its own sake.
- **Density** is a level a control asks for, by what it is for, and not a setting of the screen. A screen
  mostly keeps to one, and may use a lighter one for what is rare:

| Level | Control | Row | Mostly used by |
|---|---|---|---|
| `Glance` | 36 | see `RunScale` | The run's `Next turn` and damage entry |
| `Scan` | 30 | 32 | Run setup, Encounters, Party, Lookup results |
| `Read` | 28 | 28 | Library, Settings, Campaign, and the run's footer |

Every control the app draws is at least 24 px (WCAG 2.5.8, `MIN_TARGET`). The exception is the scroll bar,
which is `SCROLL_BAR_WIDTH` (8 px) in a lane that the column keeps for it; the wheel, the touchpad and the page
keys also scroll. Tab steps over it. No app control or text lies over a scroll bar or a splitter: the press
there belongs to the bar or the splitter. A reader table's sideways bar has its own lane below the last row.
While that lane is below view, the bar floats up to the reader's visible bottom edge, and the lane goes with
it: rows pass under the lane's hairline, as they pass under the fixed header at the top, so the bar never covers
cell text. Cells under the lane are out of view and are not controls. The bar stays hidden while its table is
below view ([Known gaps](#known-gaps)).

Reader tables keep each column at least as wide as its longest word. The prose measure never makes a table
scroll: a table that fits the pane shows whole. A table that cannot fit the pane scrolls sideways
and says how to do that. The first column stays at the reader’s left edge, with a hairline beside it that runs
through the header; a table that fits has no column rules. A rollable table keeps a slot for the roll mark
before every row's range, and its first column is sized with the slot, so the rolled row's range stays at the
others' x. The
header stays at the reader’s top edge until the table leaves view. Ordinary wheel scrolling still moves down
the note, also with the pointer over the table; Shift+wheel and a sideways swipe scroll the table. Text is
clipped at the side only where a real horizontal scroll bar can reveal it; ordinary readers never clip text
or cut it to an ellipsis.

A column's splitter is `SPLITTER_WIDTH` (10 px) wide and as tall as the column. Tab gives it focus, shown
by an accent line. Left and Right move its edge by `L`. Home, or a double-click on it, restores its natural
width, which follows the window again. Save a width only when the edge moves. Each handle has an accessible name.
Show its keys and reset action on hover and in its accessible description. Keep the same rail width on every page, including Run.

Pin the live microphone status below the page links, above the notices that scroll.
Keep Lookup, Trackers, Notes, Settings and the account line at the bottom of the rail.
Use the account’s second line for progress so that Connected stays on one line.
Keep Ctrl+K, Ctrl+T and Ctrl+J visible in all states. Mark the open panel with the selected
fill and an accent bar. A muted bar and pencil identify waiting Notes under Lookup or Trackers.
Ctrl+J and the rail resume the selection in waiting Notes. Before a campaign opens, the rail
and F1 explain that Ctrl+J leads to campaign setup. Trackers points to the visible form first.
On Session, the Notes hint identifies the current session or explains what to do first. A pointer press on a page moves focus into it.
Enter or Space on a page item keeps focus in the rail. Ctrl+Alt+1 through Ctrl+Alt+8 follow
the page order. Ctrl+, opens Settings and moves the keyboard to the page, as these shortcuts do.

Ctrl+N opens the New form for Session, World, Library, Party and Encounters. In Templates it starts
a template. In Groups it starts a group. In World it starts a note. On Timeline it moves the
keyboard to the Add controls so the DM can choose an event. Ctrl+E switches between
`Read` and `Source` in the open Library entry. Keep a built-in entry read-only. These page
shortcuts leave side panels and open menus or dialogs alone.

`Keys` (F1) sits beside Settings. The panel opens at the top with the keyboard on its scroll
area. Show the focused editor’s keys first, then the page’s own keys, `On every page`,
`Navigation` and the other controls. Put New under its page heading and show each list key once.
Use strong headings. At the default window size there is room for two columns.
Balance the groups without splitting any group. Tab reaches `Report a problem` and
`Copy system details` at the end. Enter and Space act only on a focused, visible control.
Escape, F1 or a press outside closes
the panel. Distinguish a Lookup panel from a tile, text Undo from the active pane's Undo, and
local drafts from work that needs a decision on close. In tables, Tab and Shift+Tab move between
cells and Enter moves down.

Reserve two `Small` lines below Settings for the account. A one-line status leaves the second
line empty, so an account status that wraps never moves Lookup, Trackers, Notes or Settings. Rail statuses (recording, processing, unsaved words,
sync) share one scrolling area between Campaign and Lookup. Show faults first, then waiting
work, then information. Keep the page items and the lower controls fixed. Line up status icons
with the page icons. Underline links that go straight to one item. Use a caret for a choice of
destinations and an information button for details. A failed connection opens the account and its reason. Tab order follows
reading order. Show `Trackers not read` in the status area only when the ledger, the manifest or
a house rule note in play cannot be read. Otherwise show the Due count in the icon slot of
`Trackers` while notices are due. Use `99+` for a larger count and give the full count in the
hint. The count is a separate button, `First due notice`. Press it to show the first notice.
The Trackers label opens or closes the panel, as Ctrl+T does, even when a notice is due.

On a Party sheet, show the latest check or attack in the space for the class line.
In the rail, follow the selected character until another reader roll or a
change of page or campaign. Keep each character’s result with that sheet. In other readers outside a fight,
show the dice and total beside
the pressed number until the next press. Keep the number under the pointer or keyboard in place.
Keep the result in the rail’s status area. Name the entry with `Roll`. Let the name wrap and
include it in the hint. Below the name,
show the total and what it was for, and open the full roll on a click or Enter. The result belongs
to the last press on this page. It ends on the next reader number or action tile roll, or a change
of page or campaign. Use the current entry, the note’s file name or `Note` for unnamed text.
Action tiles show the last roll for that file or linked character in this window and campaign.
Library, Lookup and pinned readers share the result for the same file. A new roll from its text,
numbers or tiles replaces only that result. Show it under an action only while the roll definition
matches. Only the participant’s Run controls write to the fight’s Log.

No rail target moves when a fight opens, pauses or ends. `DM screen` comes first and `Encounters` second.
Encounters stays selected in the list, builder, initiative setup, live fight and results. From a fight,
the rail item and `View encounters` both open the ledger and leave the fight open. A draft that needs attention stays open.
The strip on other pages keeps the fight one press away. Find paused fights under In progress.

## Widgets

The code has two halves:

- **Drawing.** `src/gui/theme.rs` and the kit (`src/gui/kit/`, one file for each part). Pages build every
  control from the kit. The kit wraps gpui-component in Splat's tokens; pages never call gpui-component
  directly.
- **Plain data.** `src/design/` holds what does not draw: the tokens, the typed messages and their one
  order (`design::outcome`), the kept results and their Undo (`design::results`), the save row's rules
  (`design::save_row`), the per-change cache (`design::memo`), the number and count formatters, and the
  design lint. A page builds the data, and a kit part draws it.

### Choose a kit part

Read the part's doc comment and its callers. See
[the kit](#the-kit) for complete layouts and the [gallery](development.md#kit-gallery) for working examples.

| Task | Shared behaviour | Page decision |
| --- | --- | --- |
| Respond to a key or button | [`on_act`, `clicked` and `on_edit`](../src/gui/kit/mod.rs) update the view and request a frame. `on_window_act` gives the handler the window and context. | What changes and, for `on_window_act`, when to request a frame |
| Offer a first step in an empty pane | [Empty state](../src/gui/kit/empty.rs) fits each action to its label and gives forms the available width up to the reading measure | Supply the purpose, first action or form and any alternatives |
| Resolve a changed file | [`Message::draft_choices`](../src/gui/kit/outcome.rs) orders the actions and asks before irreversible changes. [`DraftComparison`](../src/gui/kit/comparison.rs) aligns changed lines, scrolls to the selected group and copies either side | Supply the reviewed texts, the choices with their Undo support and the checked writes |
| Return from a form or panel | [`pane_step::Detour`](../src/gui/kit/pane_step.rs) remembers the control and checks that it is still on screen after closing | Identify the owner, the page and when the detour is open |
| Find and edit a passage | [`FindBar`](../src/gui/kit/find.rs) owns the query, matching options, navigation and Edit match. It reveals a match in a wide table once | Which documents share the same find handle and when to restore a verified match |
| Show copy confirmation | [`Button::copied`](../src/gui/kit/button.rs) reserves both labels and keeps the action name | Which object's `Copied` receipt still applies |
| Copy text or a saved file | [`Copied`](../src/gui/kit/copied.rs) writes text or a native file list and times the confirmation | Supply the owner and the text or file |
| Adjust column width | [EdgeColumn](../src/gui/kit/edge.rs) and [ListDetail](../src/gui/kit/panes.rs) support drag, arrows, Home and double-click. They keep the automatic width until the edge moves | Supply a column, default width and range |
| Step through menu choices | [Menu](../src/gui/kit/menu.rs) shows a scroll bar for a long list and brings the focused choice into view. A compact drop-down keeps details beside visible rows | Give stable keys, labels and any identifying details |
| Open a menu at a point | [`LayerMenu::at`](../src/gui/kit/menu.rs) fits the menu inside the window | Supply a point relative to the parent and the actions |
| Drag an object | [`drag::source`](../src/gui/kit/drag.rs) shows a chip. `drag::in_place` leaves the moving object visible on its own | Choose the payload and draw the object where it will land |
| Add a result from a list | [`Button::row_add`](../src/gui/kit/button.rs) keeps a quiet plus and Add visible on every row | Name the target and handle the press |
| Focus a collapsible section | [`Section::focus`](../src/gui/kit/section.rs) reveals its heading and gives it the keyboard | Request focus for one frame. Choose whether the section opens |
| Jump by initial | [`focus::type_ahead`](../src/gui/kit/focus.rs) cycles through rows and consumes unmatched letters and digits | Supply each row’s `focus::initial` |
| Record a physical roll | `field::roll` names the field and `field::roll_label` changes Roll to Use roll when filled | Supply the table or check, range, typed result and press |
| Group controls | [`group_heading`](../src/gui/kit/text.rs) keeps the title in sentence case and sets its count in muted text | Title, count and position |
| Group a character’s stats | [`text::stat_heading`](../src/gui/kit/text.rs) draws a gold serif heading | Section title and any actions beside it |
| Show supporting facts | [`fact::secondary_line`](../src/gui/kit/fact.rs) wraps a muted fact like a regular fact | Supply a label and values. Use `secondary_summary` for a compact row of labelled facts |
| Show HP | [`hp::current_type`](../src/gui/kit/hp.rs) measures and draws lost HP with more weight | Current and maximum HP |
| Edit a short preview | [`markdown::card`](../src/gui/kit/markdown/card.rs) fits complete lines and maps a press to the Markdown byte | Supply room after the title, properties and actions and open the editor there |
| Inspect a map or picture | [`markdown::image_preview(id, path, name, size)`](../src/gui/kit/markdown/viewer.rs) keeps small art at its own size and opens the same viewer as a Markdown figure | A stable id, local file, label and thumbnail size |
| Edit a document | [`NoteEditor::fill`](../src/gui/kit/note_editor/mod.rs) and [`TextEditor::fill`](../src/gui/kit/field.rs) use the page surface and show the focus ring while editing. Use the note editor for link completion, repair, changes and removal. Its picker uses the editor’s scroll column and preserves the title and Place of interrupted commands. Use `resume_task` when an answer draft owns the task. When the pane shrinks, keep a visible caret in view | Document, source mode and actions |
| Compare an editable draft with a file | [`comparison::Review`](../src/gui/kit/comparison.rs) keeps the requested snapshot and offers Compare, Refresh or Hide | Supply the disk and draft revisions and place the comparison beside or below the editor |
| Preview an object | [`link_card`](../src/gui/kit/link_card.rs) shows the object a link or row opens | Give an object row its key list and row number. Lookup uses `None` for keyboard previews because the arrows open the result in the reader. Omit the card for the open result |
| Read a spell | [`spell`](../src/gui/kit/spell.rs) draws the casting facts and the description, including options, tables and upgrades | Supply the casting facts for this creature or sheet. Choose Reference for a sheet, Preview for a card or Combat for an expanded action. The reader owns navigation and Find |
| Show an attack or spell | [`action_tile`](../src/gui/kit/action_tile.rs) keeps a sheet spell at a fixed width, separates the name from each roll in sheets and readers and marks the open spell. Use `spell_heading` in `spell_reader` with actions beside the level | Supply the resolved spell, level and optional roll. Use the reader form of `RollNumber` for separate rolls. Both give d20 rolls the same mode menu. Wrap a compact attack button with `roll_link::button` |
| Jump to a section or search excerpt | [`note_outline`](../src/gui/kit/note_outline.rs) numbers repeated headings. [`NoteHandle::show_passage`](../src/gui/kit/note_editor/moves.rs) reveals and marks the destination. Use [`Markdown::excerpt`](../src/gui/kit/markdown/mod.rs) with an [`Excerpt`](../src/gui/kit/markdown/jump.rs) for a read-only note | Supply the byte range in the current document and keep each visit with its pane |
| Scroll a passage under a fixed heading | [`scroll_column(…).fit().reading()`](../src/gui/kit/scroll.rs) keeps short text compact and gives long text the reader’s keys | Set the maximum height and supply the heading and text |
| Measure text | [Measure](../src/gui/kit/measure.rs) uses the widest line when text includes a line break | Supply the type and words as drawn |
| Measure an action | [`Button::width`](../src/gui/kit/button.rs) measures the configured button. Use [`Status::link_width`](../src/gui/kit/status.rs) for a one-line status link | Which actions to show |
| Edit a required number | [`Stepper::review`](../src/gui/kit/stepper.rs) keeps incomplete input in the same field while the DM corrects it | Give the accepted value and any rejected words. Use `on_escape` when the form owns Escape |
| Suggest a completion | [`TextField::suggestion_field`](../src/gui/kit/field.rs) keeps a Use button beside the caption and puts more names in a menu | Which names fit and where an exact match opens |
| Browse for a folder | [`TextField::with_browse`](../src/gui/kit/field.rs) keeps a quiet Browse beside the field | When to block Browse and how to use the path |
| Filter a search in place | [`TextField::search_tool` and `search_edit`](../src/gui/kit/field.rs) keep Clear, focus and Undo. [`FilterBar::search_actions`](../src/gui/kit/creature_filter.rs) adds search commands to an existing Filter menu and includes typed filters in its count. [`creature_filter::chip` and `remove_label`](../src/gui/kit/creature_filter.rs) give the button and menu the same name | Which words to insert or remove |
| Choose a safe action for Enter | [`PickerSource::preselect`](../src/gui/kit/picker.rs) can select a match, select Create or wait for a choice. Use `ranked` to refresh the suggestion after a sync. Use `Answer::Deferred` while the host handles a choice. Use `allow_create` and `create_detail` to control the creation row | Which names are safe to accept, whether creation is available and where it writes |
| Show a file and template under a creation action | [`Hosted::stacked`](../src/gui/kit/picker.rs) puts the detail below the name | The path and template |
| Complete a search value | [`Hosted::suggestions`](../src/gui/kit/picker.rs) keeps typing in the field while the picker handles navigation and selection | Which values to suggest and how to insert them |
| Keep a row visible while choosing a command | [`Keys::rows`](../src/gui/kit/key_list.rs) places the menu below or above the whole row. For a custom row, add [`LayerMenu::on_row()`](../src/gui/kit/menu.rs) inside it | Supply the row and its commands |
| Give a row one action for click and Enter | [`Row::bind`](../src/gui/kit/list.rs) uses the list's focus and action | What opening the row does |
| Show a title and detail | [`two_line_row` or `list::two_lines`](../src/gui/kit/list.rs) lays out both lines | Content and search terms |
| Choose and inspect an entry | `Keys::toggle_on_space` gives Space to the box and leaves Enter and click to the row | What to tick and what to open |
| Align a pinned save row | `FormLayout::groups_width` gives the header and groups the same width | Which form owns the row |
| Fold a branch in a measured list | [`ListPlaces::splice`](../src/gui/kit/list_place.rs) updates the list and its saved position together | Supply the range of rows to remove and the number to insert |
| Follow a row during refresh | [`Keys::track_active`](../src/gui/kit/key_list.rs) keeps the scroll position | Use `suggest` for a ranked default, lazy `RowIds` for large searches and `set_active` to reveal a row. Pass the total to `opens_as_it_moves` to navigate beyond a preview |
| Search a `ChoiceList` | [`picker::Indexed`](../src/gui/kit/picker.rs) searches the index and reads visible rows. `Picker::initial_search` resumes a search after creating an object | Index, revision, exclusions and optional action preview |
| Choose a World type or parent | [`world_type`](../src/gui/kit/world_type.rs) lists the built-in types, searches campaign types and checks locations | Field or creation action, current choice including any unavailable place, and destination |
| Offer another way to create from the same search | [`Picker::create_alternate` or `Hosted::create_alternate`](../src/gui/kit/picker.rs) adds a choice after Create | Label and action for the typed words |
| Keep a hint clear of a control | [`tooltip::anchored`](../src/gui/kit/tooltip.rs) handles placement and wrapping. Use `tooltip::focus_tip` for a scrolling keyboard selection | When to show the hint |
| Follow a short form with a reader | [`Pane::fit()`](../src/gui/kit/panes.rs) lets the form shrink to its content and scrolls a long form | Supply the form and the reader below it |
| Keep a warning with its object | [`PlainLine::key_by_choice`](../src/design/outcome/plain.rs) gives its controls a stable focus key | Use the object and the scope of its action |
| Show a result with Dismiss | [`Message::dismiss`](../src/gui/kit/outcome.rs) keeps Dismiss beside a simple result | Supply the words and the close icon |
| Fill the remaining editor width | [`Pane::note_column`](../src/gui/kit/panes.rs) fills the available space | The pane's padding (`inset`, `padded`, `flush`) |

When the shared part almost fits, separate the varying choice from the shared rule.
For example, [`Hosted::wrap_arrows`](../src/gui/kit/picker.rs) lets the slash menu opt into
wrapping. The key list implements the movement. Other pickers keep their usual end stops.

### Theme

`gui::theme` has `colors()` (every token of `design::tokens`, plus `backdrop`, `shadow` and `selection`),
the spaces `XS S M L XL XXL`, `ICON_SLOT`, `RADIUS_CONTROL`, `RADIUS_LAYER`, `HAIRLINE_WIDTH`,
`FOCUS_WIDTH`, `MARK_WIDTH`, `LINE_GAP`, `MIN_TARGET`, `SCROLL_BAR_WIDTH`, `SPLITTER_WIDTH`, the rail,
panel and measure widths (`READER_MEASURE`, `LIST_MEASURE`, `FORM_WIDTH`, `PANEL_MIN_WIDTH`, …),
`Density::{Glance, Scan, Read}.control()/.row()`, `RunScale` (`RUN_COMPACT`, `RUN_REGULAR`, `RUN_LARGE`,
`fit`) and `Type` (the 19 roles). Set text with `.ty(Type::Body)` and icons with `.icon_font(Type::Body)`
(trait `TypeExt`). `theme::install` loads the fonts and sets gpui-component's theme from the tokens. The
colours are `design::Color` tokens (8-bit sRGB); `theme::color` turns one into a GPUI colour, and
`colors()` is built from them. A test (`the_gpui_theme_is_the_design_tokens`) keeps the GPUI colours equal
to `design::tokens`. The theme uses `Type` and `RunScale` directly. Import `TypeFace` for `size_px()` and
`line_px()`. The macros `token_sizes!` and `token_roles!` read each size and density by its own name.
Only sizes without a token (`MARK_WIDTH`, `LINE_GAP`) use numbers in the theme. The design lint
(`theme-copies-token`) finds copied values.

### Motion and scrolling

- The resting thumb uses `field_border` for at least 3:1 contrast with its track.
  On hover it uses `faint`. Its width stays the same.
- Tab reaches a tracked reader or dialog body when it overflows. Up and Down move a line.
  Page Up and Page Down move a page less one line. Home and End reach the ends.
  A sideways table has its own stop for Left, Right, Home and End. A field or list inside
  the reader keeps its keys.
- Text cursors do not blink. Motion draws the eye during long sessions, so no scroll that the app makes
  is animated (R43): it lands in one jump. The DM's own wheel and drag scroll as usual.
- The app moves a column by itself only for a reveal or a typed jump, from a closed list (ruling M18).
  The kit part is `kit::reveal` (`reveal::revealed(element, &handle, align)` for one frame,
  `reveal::reveal(&handle, align)`); a Markdown view jumps with `.jump_in(&handle)` and
  `markdown::jump_here`. The list:
  - A form that the DM opened comes whole into view once, in the column of the pressed control (R34,
    R44, R46).
  - A press whose result comes later (issue #698) waits, and moves nothing, until the result comes.
  - `LinkedHeading`: a reader opened at a linked section shows that heading at the view's top (the
    World, Lookup and Library readers). For an excerpt, show the paragraph or row that supplied it.
    A recording's text opened at a timeline marker shows the
    marker's line at the top. It is measured again until it lands, so a resize before the column moves
    keeps it right.
  - `ListedRow`: a list opened at a row shows the row before it at the view's top (the Timeline's list,
    M0556). History brings an opened run into view and starts its detail pane at the top,
    including when another page opened it (M0194).
  - `AddedTarget`: the card that took what the DM added from another column (an encounter's group that
    a creature from the Add pane went to) comes whole into view, once for each add (M0226).
  - `CheckResult`: a journey's check whose result an act just wrote (a roll, an entered number) comes
    whole into view (the Timeline detail, M0546).
  - `OpenMenuControl`: a row's `⋯` whose menu is open when its pane shrinks comes back into view, so the
    menu does not hang from a control that the DM cannot see (the Encounters lists, M0259).
- The least scroll keeps a whole control in view: nothing when it is whole in view; else its nearer edge
  at the view's edge; its top at the view's top when it is taller than the view (M-P0.25).
- One rule ends each of these requests and each retry (Sol 2-011). The DM's input to the request's own
  column ends it: a wheel over it, a press or drag in it, a key that moves a view or a caret or presses a
  control, typed text. Input to another column never ends it, and a focus move is not an end. So a
  column stays where the DM leaves it (review of PR 770).
- A request for the keyboard from another page needs no reveal of its own. The Settings sign-in field
  takes the focus, and its pane brings it whole into view by the least scroll (M0541). A failed Connect
  in Settings brings its kept cookie, its cause and Connect whole into view (M0279).
- Timeline details scroll independently. Keep the kind, save state and actions above the form.
  The header scrolls too when the header and footer would leave less than one control row.
  Each event opens at the top. Keep its position while searching, filtering or returning to
  the same event. Put its results in its own footer in both layouts.

### The kit

Start with the layout that matches the task. The [interactive kit gallery](development.md#kit-gallery)
shows working controls, a list with its editor and preview, and settings with a save row.
The examples use sample data and the same parts as the app.

- Supply the title, context and actions to a page header. Pass each control with `.into()` so the
  header can align the first visible mark and move actions together when the width changes.
- Use `ListDetail` for one or more lists beside a reader or editor. Each list has a `ListSize` with a
  saved column ID, its preferred width and limits. The kit owns the splitter, gutters and focus order.
  The detail gets the rest of the width. Use `inset_detail` when the form provides its own inset.
- Use `Pane::form` for a scrolling form and `Pane::editor` for a header above an editor with its own
  scroll. Give the pane the Undo scope for its content and the messages that belong to that scope.
- Use `FormLayout` for groups of fields or settings. The page supplies each group in reading order.
  The kit decides when groups can stand side by side and which scroll and Undo scope each uses.
- Give a message or dialog each action with `.action(control)`. Use `Button::destructive` for a
  choice that loses data. The kit places it last, keeps the gap when the actions share a line,
  and keeps help with its choice. A dialog gives the keyboard to a safe choice.

The design lint catches direct imports of the underlying widget libraries in pages, hand-built
overflow triggers, copies of the page header rule, empty headings and wrapping rows of buttons.
Across `src/gui/`, it checks direct `Button` calls for an inline `if` that returns “Copied”,
including `"Copied".to_string()`. Check labels prepared elsewhere during review.
A separate status may say “Copied”.
Keep the layout decision in the kit when a new case needs it.

Ids are `impl Into<ElementId>`, words `impl Into<SharedString>`, and handlers
`Fn(&ClickEvent, &mut Window, &mut App)` unless the row says otherwise (`cx.listener` makes them).

| Part | Call | Use |
| --- | --- | --- |
| Return focus (`pane_step`) | `Detour::show(owner, open, page, window, cx)` | Call on each draw, before the form takes focus. A changed owner ends the return. The window keeps the active field or note before a mouse press moves focus. |
| Find (`find`) | `Pane::find(&handle, placeholder)` or `FindBar::new(id, &handle)` with `Markdown::find` or `NoteEditor::find` | Share a `FindHandle` across the documents of one pane. Use `current_match` and `restore_match` to carry a match between readers of the same text. The bar offers Match case and Whole word. Keep its options clear of the scroll bar. Editors also offer Edit match and Replace. |
| Clipboard | `Copied::write(owner, text, window, cx)`, `Copied::file(owner, path, window, cx)` | Keep the receipt with the object. Show confirmation while `owner()` matches. Keep the file receipt alive after confirmation so other apps can paste the file. Report a failed copy. |
| Drag | `drag::source(element, drag)`, `drag::in_place(element, payload, start)`, `drag::target(element, accepts, mark, on_drop)` | Use a chip for a transfer. Use `in_place` when the source follows the pointer, as on a canvas or a column splitter. |
| Text (`text`) | `text(Type, Hsla, words) -> Div`, `one_line(Type, Hsla, words)`, `text::as_written(Type, Hsla, words)` (the DM's own words in a role, never in capitals), `text::lines(Type, Hsla, words, n)` (at most `n` lines, the last cut with `…`), `text::path_line(Type, Hsla, path)` (a file path cut at its start), `icon(glyph, Type, Hsla)`, `label(words, count)`, `text::group_label(words, count)`, `text::stat_heading(title)`, `heading(Heading::{Group{title,count}, Section, Panel, Name}, first: bool)`, `rule()`, `gap(Pixels)`, `text::any(element)` | Use `group_heading` for a group, `group_label` on an existing line and `label` for compact captions and column headings in tracked capitals |
| Button (`button`) | `Button::{primary, secondary, quiet, destructive}(id, label)` or `Button::row_add(id)`, then `.icon(glyph)`, `.key("Ctrl+S")`, `.hint(words)`, `.blocked(Option<reason>)`, `.density(Density)`, `.selected(bool)`, `.fit()`, `.full_width()`, `.focus_handle(&FocusHandle)`, `.name(words)`, `.key_before(Option<key>, shown)`, `.on_click(f)` | One enabled primary per window. A dialog reserves it for its commit. Otherwise the current page owns it. On the live Run page it belongs to Next turn. Other candidates use a secondary border. A primary's key matches the colour of its words. `key_before` puts a number key before the words in `Small`, muted while the key works and faint otherwise. With `focus_handle` a button shows its focus ring whenever it has the keyboard, even when a click opened its dialog. Find it by its words, its `.name`, or `id:<id>` (`button::element_name`). |
| Action rows (`button`) | `button::line(buttons)`, `flush_line(buttons)`, `inline_line(buttons)`, `toolbar(first)`, `inset_toolbar(first)`, `form_actions(cancel, commit)`, `inline_form_actions(cancel, commit)`, `form_with_hint(cancel, hint, commit)` | The row aligns each target and makes room for its neighbours. Give it the controls themselves. See [Buttons and actions](#buttons-and-actions). |
| Icon button | `IconButton::new(id, glyph, name).hint(words).toggled(bool).blocked(Option<reason>).on_click(f)` | `⋯`, `×`, a view toggle; never an action that needs words. A blocked icon shows its reason on hover and keyboard focus, just like a text button |
| File link (`file`) | `OpenFile::Show(path).link(id)` or `OpenFile::Edit(path).link(id)` | Open a file in its usual app or in Obsidian. Pass the path through to the window so it can check the file when the DM presses the link. |
| Link (`link`) | `Link::new(id, words)` or `link(id, words)` for a move to a place or a web address; `Link::object(id, words, to)` for a link to a campaign or Library object; then `.small()`, `.wrap()`, `.cut()`, `.hint(words)`, `.name(words)`, `.on_click(f)` | A move to another place (a note, a file, a page), never an act that changes data. Accent words, underlined, the focus colour on hover; at least `XL` wide and 24 px high. One line by default; `.wrap()` for words of unknown length (a note's name, a path): in a row it gives way to the row's other parts and wraps there; `.cut()` gives way the same and keeps one line, cut with `…` (a name in a tile's row). A link to an object is a `Link::object`: `to` is its `lookup::card::Destination`, where its press goes, found once by its host, and the link has its card. A middle click on a link to an object opens the object beside, in Lookup, as a page's "open beside" does; `kit::Link` does it for every page, from that one place. A link to a place or a web address has no second place to open in: a middle click on it does nothing |
| Spell (`spell`) | `spell::parts` for a reader, `spell::compact` for a card, combat panel or character sheet, `spell::facts` for a bounded preview | Put the same labelled facts above the description. Keep named effects and scaling rules in bold for printed spells. Preserve authored Markdown. A reader places the parts in columns and keeps its links. Keep compact Markdown passive. Put cast numbers first on a preview and separate targeting and roll controls first in combat. Show level, casting time, range, duration, concentration, area and save before muted school, components and classes on a card. In combat, keep components with the casting facts and put school and classes after the rules. For an upcast spell, label the printed level just above its description. Apply creature exceptions to the cast and keep the printed spell intact. Keep the imported description and casting facts for a character’s own spell. When only the sheet attack gives its range, use it on the card and in both open sheet views. |
| Link card (`link_card`) | `Link::object(id, words, to)`; `Row::object(to, list, row, window)` for Lookup results and links in a session outline; every note link and bold name the Reader's Markdown draws has one (`Markdown::destinations` for a host with its own rule) | Rest the pointer or keyboard on a link for 500 ms to see a card below or above it, clear of every line of the link and inside the pane. Show the name in `Strong` and the kind in muted `Small`. For a spell, put the action of the trigger in the header (`Read spell`, `Preview roll` or `Choose a target`). Show a creature’s CR, AC, HP and speed or an item’s kind and rarity, then the first line cut with `…`. For a spell, show level, school, casting time, range, components, duration, concentration and classes with the complete description at up to `READER_MEASURE`. Keep tables and named options readable. Open the link to use links and dice. Scroll a long spell with the wheel over the link or card, or Page Up and Page Down on the focused link. Keep the same scroll position when the pointer moves from the keyboard-focused link to its card or back. A row keeps its keyboard preview only while the list or its search field has focus. Lookup opens the active row in its reader and omits the card for it. Keep arrows and Enter with the link or list. Other cards take no press. Escape, an outside press, leaving the link and its spell card, moving focus, losing the link or deactivating the window hides the card. A new card starts at the top. Refresh a visible card when its note changes. An unrelated edit keeps its scroll position. Missing or ambiguous links say so. Keep cards out of Ctrl+F and hide them while a menu is open. The window owns one card. The link and card use the same destination. A spell tile supplies its own resolved spell, including any changes to the cast, without looking up the spell by name. |
| Physical roll (`field`) | `field::roll(id, typed, label)` and `field::roll_label(typed, automatic)` | Keep the action beside the field. Enter and Use roll record the typed result. Only an empty field permits a new roll. |
| Text field (`field`) | `TextField::new(id, value).placeholder(..).name(..).masked().disabled(bool).width(px).on_change(\|&str, window, cx\|).on_enter(f).on_escape(f).on_blur(f)`, `.on_replace(cx, f)`, `.suggestion_field(caption, names, exact)`, `.focus(bool)` / `.focus_selected(bool)`, `.text_type(Type)`, `.trailing(element)`, `.search()` | One line. Each render updates the placeholder without changing the text or Undo. Use followed by a suggested name replaces the text as one edit. Use `search_tool` for an action beside Clear and `search_edit` for a checked replacement of the search words. `search()` for a search field: the magnifier in muted at its left, then the words. `trailing` puts a control inside the frame after the words: an editable combo's chevron (the Library's folder fields, `forms::folder_combo`). `text_type(Type::Heading)` for a name that heads its editor. Two-way sync with your `String`: give the value each frame, take edits in `on_change`. `focus(true)` takes the keyboard with the caret after the words (a field that opens for typing); `focus_selected(true)` takes it with all the words selected (a rename that a press opened). Give either for one frame. `on_escape` stops the press there: the window's Escape does not also run. See [Text fields](#text-fields) |
| Editor | `TextEditor::new(id, value).placeholder(..).name(..).rows(n).indent(bool).mono().text_type(Type).markdown_source().fill().focus(bool).handle(&EditorHandle).own_write(bool).follow_links(from).on_note_link(f).on_change(f)` | Several lines that wrap. A filled editor uses the surrounding surface. A press anywhere in its frame puts the caret in it. Its words are in its type: `Body` by default, `Prose` with `markdown_source()`, `Mono` with `mono()`; `text_type(Type::Prose)` for a note. `EditorHandle::show_words` is the field's own edit and keeps its Undo history; `show_other_words`, or a changed value without `own_write(true)`, ends it. `markdown_source()` styles Markdown where it is typed (`kit::markdown_source`: bold, italic, code in Hack with a fill, faint markup, accent links, a rule under each section heading; a `splat:` mark that Splat wrote is shown raw, faint as markup: folding it needs an editor that can hide text, which gpui-component's cannot do safely). `follow_links(from)` lets a click with Ctrl (Cmd on a Mac) on a link in the words follow it: a note opens in Lookup, a web link in the browser. A link that names nothing and a dice link do nothing (rolls are made in a reader, not in its source); a plain press only places the caret, a press with Shift or Alt also held is the editor's own selection gesture, and a press that moves more than 3 px, leaves the editor or leaves the window follows nothing (a drag that ends on a link only selects). `on_note_link(f)` opens a note link the caller's way (a session note: an event in the Timeline). Give it to every editor of Markdown or notes |
| Editor handle | `EditorHandle::new(placeholder, window, cx)`, `.caret(cx)`, `.set_caret(byte, cx)`, `.select(range, cx)`, `.selection(cx)`, `.words(cx)`, `.show_words(words, window, cx)`, `.focus(window, cx)`, `.focused(window, cx)`, `.bounds_at(byte, cx)`, `.caret_bounds(cx)` | An editor state that the page keeps (in its `State`, by what it edits), to read and place the caret and to write at it. `bounds_at` places a layer at a character |
| Note editor | `NoteEditor::new(id, NoteSnapshot, NoteLinks).handle(&NoteHandle).name(..).fill().on_note_link(f).document(NoteFile).on_edit(f).on_step(f).previews(Previews).on_embed(f).on_destination(f)`, `.scroll_in(&ScrollHandle)`, `.lands(&Landing)`, `.entry(name)`, `.managed(fn)` | Edit [formatted words in place](#notes-and-templates). When the pane shrinks, keep the caret visible unless the DM scrolled away from it. The editor fits its picker to the [room at the caret](#menus-drop-downs-and-choices), handles Ctrl+K and keeps interrupted Create names and places with the originating command or task. In World, Lookup and Canvas, `resume_task` returns to an unfinished answer when the DM presses its open checkbox. Typing in the document still edits the source. Use the shared Find options for Replace. A filled note sits directly on the page and shows its frame on focus. The caller's draft (`NoteBody`) owns the Markdown, revision and typing history. Each editor follows its `NoteSnapshot` by the logged changes. `on_edit` takes an edit to the draft and answers in the same call. `on_step` asks the draft to undo or redo. `NoteRead` gives the Markdown and selection at one revision. Keep a `Place` to track a position across events. Every editor takes `NoteLinks` for the [link picker](#links-in-a-note). Use `gui::links::note_links` by default and `links_in` to distinguish World and Lookup. Complete a heading, block or label there. Offer a plain note or **Create by type** without clearing the name. Use Change link, Remove link and Open beside in the link menu. `previews` supplies read-only content for whole blocks at one revision. `on_embed` opens the note named by `From` and `on_destination` follows a link from its own file. `rows(n)` gives the text a scrolling field of n lines and leaves room for results below it. `scroll_in` puts the note in the caller's page (a reader's pane): no box and no fill, its words at the page's text edge, no room below its last block, and a focus ring around the words while it has the keyboard (`marked_by_caller()` leaves that mark to the caller: a DM screen tile's title rule); the caret comes into the pane's view and PageUp and PageDown scroll the pane. `lands(&landing)` lets the pane's typed jump to a heading land on the note (World's and Lookup's readers). `entry(name)` names the entry a pressed dice number rolls for. `managed(fn)` names the blocks the caller manages (a world entry's Splat data): each is one segment. Up and Down skip it. A press opens it whole. Draw it as one muted `Small` line, `⋯` and its name. World's and Lookup's editors of one world entry are two views of one draft (`world::texts`): one history |
| Sections menu | `note_outline::button(id, trigger, word_count)` and `note_outline::choices(&headings, jump)` | Build choices when the menu opens. Use the note’s current headings in order. Repeated headings show their occurrence and count. |
| Note handle | `NoteHandle::new(placeholder, window, cx)`, in bytes of the note's Markdown, `.read(cx)` (`NoteRead`), `.toggle_source(window, cx)`, `.is_source(cx)`, `.caret(cx)`, `.show_passage(range, window, cx)`, `.set_caret(byte, window, cx)`, `.select(range, window, cx)`, `.select_with_direction(range, reversed, window, cx)`, `.follow(&NoteSnapshot, window, cx)`, `.bounds_at(byte, cx)`, `.caret_bounds(cx)`, `.focus(window, cx)`, `.focused(window, cx)` | A note editor's state that the page keeps, one per note and place. A new handle is at rest: nothing is open and the whole note is drawn. Every read comes from the model, never from the text area; `follow` is the catch-up the editor makes when it is drawn with that snapshot, made now. The page writes words only to its draft; an edit the editor finds during a handle call goes to the draft at the end of the event |
| Comparison (`comparison`) | `DraftComparison::new(id, draft, disk).source().headings(draft, disk)`, `Review::action(seen_at, revision)`, `Compare::button`, `Compare::apply` | Align the draft and disk text with `design::aligned`. Mark changed lines and hatch missing lines. Show the count and heading, Previous and Next, and a copy button on each side of the selected change. Scroll to the change even after a wrapped paragraph. Fill spare height with preceding lines at the end. For an editable note, keep one review per reader. A new disk version ends the old comparison. Typing leaves the snapshot in place until Refresh. See [Keeping a draft](#keeping-a-draft) |
| Reveal (`reveal`) | `reveal::revealed(element, Option<Align::{Least, Top}>)`, `reveal::reveal(align)`, `reveal::ask(bounds, align, window, cx)` | Bring a row into view, for one frame, in the kit scroll around it: a plan row after an add, a check's result after a roll. It is an ask that the scroll takes (`scroll::takes_asks`). See [Motion and scrolling](#motion-and-scrolling) |
| Editable value row | `world::reader::value_row` with `Button::quiet` | Keep the label, value and visible Change action level. Group empty values on one line of add actions. |
| Field block | `field(caption, Option<help>, Option<error>, control) -> Div`, `help(words) -> Div` | Use `TextField::field(caption, warning, help)` for a warning that blocks work. The input reads the warning and uses the caption as its default name. Show the caption, control, warning, help, error, then `L`. See [Fields and help](#fields-and-help) |
| Value block (`value_block`) | `ValueBlock::new(HeadingRow::new(title).note(HeadingNote::..).action(Button), first).field(..).save_row(..).messages(Vec<Message>)` or `.end()` | One settings value: heading row, field, save row, its messages. Its stages are typed: a field comes before its save row |
| Fact (`fact`) | `fact::fact_line(label, values)`, `fact::secondary_line(label, values)`, `fact::secondary_summary(words)`, `fact::words(label, values)`, `fact::tile_label(..)`, `fact::roll_tile(label, number)` | `Label: a · b` on its own line (no line ends at a dot). In a compact summary, keep the first word of each value with its label and each quantity with its unit. An ability score (`Str: 8`) and modifier share one roll button. |
| Action handler | `kit::on_act(cx, change)`, `kit::clicked(cx, change)`, `kit::on_edit(cx, change)`, `kit::on_window_act(cx, act)` | Use `on_act` for Enter or Escape, `clicked` for a button and `on_edit` for a value. Each requests a frame. Use `on_window_act` to move focus or handle a key that can do nothing. Its handler calls `cx.notify()` when needed. |
| Stepper (`stepper`) | `Stepper::new(id, name, value, range).well(px).blocked(Option<reason>).grouped()` then `.on_change(handler)`, `.on_enter_or_leave(handler)` or `.review(rejected, handler)`. Use `.on_escape(handler)` before binding to give the press to the form. Then optional `.change().signed()`, `stepper::well_for(window, digits)`, `stepper::digits(n)` | A value that the DM can change: `Decrease <name>`, a well to type in, `Increase <name>`. Use `.compact()` in a 24 px list row to fit the well and both buttons. Up and Down in the well do what `+` and `−` do. See [Editable numbers](#editable-numbers) |
| Action tile (`action_tile`) | `action_tile::tile(…)` for readers, `compact(…)` for sheet attacks and `spell(…)` for sheet spells. Use `spell_for(…)` for a reference reader with Find and its own focus handles. Use `appearance(highlighted)` for inline rolls and the linked sheet in Run | Show a spell card on hover or keyboard focus until the description opens. Keep roll instructions with the cast numbers. A save with no damage opens the description in Party and the reference reader. Keep it available for targeting in Run. The reader adds Find and its own focus handling. A sheet spell shows its name on up to two lines, then compact facts. Use no icons. Press the name or facts to read. Each effect has its own Roll or Preview roll row. Both targets take Tab, Enter and Space. The open tile has the selected fill and warm left mark. Use `spell_heading(name, level)` for the title band and append actions beside the level. Give `spell_reader(id, heading, words)` a maximum height so only the text scrolls. Reserve the accent edge and stronger name for an armed action or roll preview. |
| Roll number (`roll_link`) | `RollNumber::new(id, words, Type, RollLink, RollSource).score(label).roller(Option<row>)` | Use `.score(label)` for an ability check or `.row(label, detail, column)` for aligned rows. Use `.in_cell` for a right-aligned stat cell or `.in_reader` for initiative, saves and independent attack and damage rolls in combat. Keep the underline, the reader’s Tab stop and its scroll behaviour. Tab brings the whole roll button into view for checks, saves and skills. Enter, Space or a click rolls it through the same request as a Markdown dice link. Right-click or Shift+F10 chooses the d20 mode on a tile, a number, an inline dice link or a compact attack. Use `roll_link::button(button, ask, inspired)` for a compact action. A live sheet passes its participant’s inspiration rule to `roll_link::modes`. With `roller` it rolls for that run row, else it previews |
| Measure (`measure`) | `measure::width(window, Type, words)`, `icon_width(window, Type, glyph)`, `digit_width(window, Type)` | Measure the widest line before wrapping. A link label can span lines and keeps one keyboard stop. Markdown uses the same measurement with styled runs |
| Tree lists (`list`) | `TreeRow::Plain`, `TreeRow::Fold(Option<FoldHeading>)`, `tree_heading(title, count, first, fold)` | Use `.inset(depth)` to indent a label. For a tree with selectable parents, use `Keys::tree(node, set_open)` and `TreeRow::Fold(…).show(width, depth, row)`. Use `.compact(row, depth)` for inventory. Indent the arrow with the name. The arrow folds the branch and the name selects the row. Left and Right move between parent and child or fold and expand a branch. Pass the width clear of the scrollbar. The row receives the width left after the indent, arrow and gap. Keep the same column for siblings, including leaves. |
| Rows (`list`) | `Row::new(id, name).height(px).grows().selected(bool).focus_handle(&FocusHandle).inert(bool).on_click(f).child(..)`, `two_line_row(id, title, detail, selected)` | List rows with hover, selection and focus. `grows` makes `height` a minimum, for words that wrap. `focus_handle` gives the row a handle the caller keeps, for a list that moves the keyboard from row to row (a DM screen tile's rows: the chosen row is the row with the keyboard). `inert` draws it with no press, hover or keyboard (a tile's content in Arrange mode) |
| Tabs (`tabs`) | `Segmented::new(id, options, chosen).small().on_select(\|&usize, window, cx\|)` | Page tabs and small exclusive choices: words with an underline, no pill and no fill (the chosen segment has no hover fill). Each segment is as wide as its words in their widest state (`Strong`), and its words start `S` from its left edge, so nothing moves when the choice changes. `.small()` for sub-tabs in a narrow pane (`Small` words). Tab stops once on the chosen segment, or the first when none is chosen. With the keyboard on a segment, Left and Right choose the one after or before it and wrap (`tabs::KEYS`, listed in the Keys panel); a field in the page keeps its own Left and Right. Ctrl+Tab and Ctrl+Shift+Tab (the app's keys, `tabs::step`) step the row of the innermost tabs scope on the keyboard's path: give the narrowest element that holds the row and its page `kit::tabs::scope(element, row_id)` (`scope_with` when the element has a key context of its own), so they work from the tab's page and not from a pane beside it. A step starts where Left and Right start: the tab with the keyboard, else the chosen one. A small exclusive choice gets no scope, so it heads nothing |
| Checkbox (`checkbox`) | `Checkbox::new(id, label, checked).focus_handle(&FocusHandle).mixed(bool).name(words).hint(words).blocked(..).on_click(f)`, `Switch::new(id, label, on).blocked(..).on_click(f)` | Yes/no settings. Supply `focus_handle` to give a checkbox the keyboard and show its ring when jumping to a notice. `mixed` draws a dash and reports a mixed state. Use `hint` to explain the count and what a press does. Words that wrap stay inside the press target. A line that cannot be chosen shows its words alone, muted, in `Small`, with no box |
| Menu (`menu`) | `MenuButton::more(menu_id, trigger_id, subject)`, `MenuButton::new(id, Button).match_width().item(MenuItem::new(label).icon(..).checked(bool).blocked(Option<reason>).destructive().key(words).detail(words).on_click(f))` | Use `more` for a row’s `⋯`. For a tracked or blocked trigger use `IconButton::more`. Use `IconButton::overflow` for a named group. Reserve `IconButton::SIZE`. A keyboard row menu uses `row_menu` to announce the same popup whether opened by click or Shift+F10. `MenuItem::detail(words)`: one muted `Small` line under its words that says what the choice is (a tile kind's `about`), inside the item's one target, read as part of its name; a blocked reason takes its place. Use `MenuButton::icon(id, IconButton)` for a square icon trigger. `match_width`: the menu is at least as wide as its button (`Add tile`). `items_when_open(f)`: items made from data (a note's headings in the Outline) are made only in a frame that draws the menu open. Page Up and Page Down move by one view with a row of overlap. The scroll bar has its own lane. If the wheel hides the focused choice, its hint disappears. Enter or Space reveals the choice before a second press acts. See [Menus, drop-downs and choices](#menus-drop-downs-and-choices). Menus and the Conditions grid share `focus::type_ahead`. An unmatched letter leaves the focus in place and cannot trigger a page shortcut. |
| Status menu | `StatusMenu::new(id, Status).item(MenuItem)` | A status that opens a menu under it (`2 notes need fixing`) |
| Drop-down | `Dropdown::new(id, name, static_words, chosen)` or `Dropdown::keyed(id, name, rows, chosen).placeholder(..).blocked(..).lock_when_blocked().width(px).density(..).small().focus(bool).command(MenuItem).on_select(\|&key, window, cx\|)` | Use `compact_choices(width, hints)` for a short row with identifying details beside it. Use fixed words as keys only for fixed app choices. For data, supply (key, words) pairs. The selected value, keyboard focus, locks and press follow the key. Give equal package and campaign names distinct folder labels. Choose one value from a list that stays small (kinds, sides, a campaign's settings); a list that grows with the campaign uses `Picker`. The design lint counts each `Dropdown` whose choices are not a fixed set (an array or a constant, or one through a method that keeps its size: `map`, `iter`, `collect`) against its file (`dropdown-from-data`): a new one is a reviewed raise with what its list grows with. Its value is `Body`; `small()` only for the rail's campaign switcher (two lines of a long name). `lock_when_blocked` shows a lock in place of the caret and keeps the words in the text colour while it cannot change (the campaign switcher). `focus(true)` for one frame gives it the keyboard |
| Popover | `Popover::new(id, Button, content).on_status(..)` | Content in a raised layer under a button. As it opens, its first Tab stop takes the keyboard (unless its content takes it, a search field); Down and Up move between its Tab stops and wrap (not in a text field or a key list, which keep their own); a popover taller than its room scrolls by key (not in a text field or a key list): Down and Up by a line when it holds no other Tab stop to move to, Page Down and Page Up by its view less a line, Home and End to its ends, and Tab brings the control with the keyboard back into view; Enter or Space acts on the control; Escape closes it and gives the keyboard back to its button. Each control in it is a Tab stop |
| Picker (`picker`) | `Picker::new(id, name, source, cx).chosen(words, Option<key>).title().search_name(..).clear(words).create(verb).create_alternate(label, action).density(..).width(px).blocked(..).on_pick(\|root, Pick<key>, window, cx\|)`; the source is a `PickerSource<V>` (`revision`, `find(words)`, `count`, `rows(range)`, `position(key)`) | Choose one object from a list that can grow with the campaign (encounters, events, sessions, World notes, encounter groups): use it in place of a `Dropdown` for any such list. `kit::picker::open(id, window, cx)` opens it from a menu item (an encounter's group's `Move to another encounter…` opens the card's Belongs to); a layer a menu item opens gives the keyboard back to that menu's button and, while its own trigger is out of view, opens from that button. The trigger opens a search over a key list. Use `initial_search(words)` to reopen with the pending search after a trip to another form. Use `Hosted::suggestions` for a list that completes part of an existing search field. For a deferred choice, the host closes or replaces the list on success. A refusal keeps the search and active row. Use `Hosted::stacked` to give the file and template their own line under a creation action. Its usual frame matches a drop-down. Use `.title()` when the chosen object is the page title. Show one line of `Title` text with a caret after the words, an ellipsis when needed, the full name on hover and a border only on keyboard focus. The picker asks its source for the matches once for each change of the words or of the source's revision, and for the rows in view only, so an open, a key and a redraw cost the rows on screen; the caller answers from an index where it has one. A row is its object's key: two of one name are two rows, told apart by their `detail` (`Detail::Path` shows the folder when the file is named as the row, else the path, cut at its start; `Detail::Words` for a state such as `Not saved yet`). A press picks only the key it drew, and only from the results it drew from; after a change it does nothing. The search has the keyboard as it opens, and the chosen row is active and in view; typing filters and makes the first match active by default. For a nonempty search, `preselect` returns the row to select, the match count for Create or `None` to wait for a choice. For a `ranked` search, rerun `preselect` when the source changes. Keep an explicit choice by its key. `Hosted::with_search_words` gives the pick handler the original spelling; Up, Down, Page Up and Page Down from the search and the list, Home and End move the caret in the search and the active row in the list; Enter picks; while an input method composes, every key is the search's. Escape clears typed words first. From an empty search or the list, it closes and gives the keyboard back to the trigger. Show `clear` first for no choice. Check it only for an explicit empty choice. A placeholder alone checks no row. In a picker that also offers `create`, typing puts matches first, followed by Clear and `Create “words”`. Use `create_alternate` for one extra choice such as `Create by type…`. Offer it only when Create is available and require an explicit choice by click or arrows and Enter. Both actions use the same trimmed words. No match says `No choices match. Try fewer words.`; more matches than fit scroll. When the active object leaves the source, no row is active |
| Raised surface | `menu::raised()` | The surface of every layer over the page: `raised`, the `rule` hairline, the layer's corners and the large shadow. A layer a part draws itself (the note editor's link picker) starts from it |
| World type and place | `world_type::menu_for`, `world_type::choose`, `world_type::place` | Use the same descriptions in World, Lookup and canvas. Offer **Another type…** for a campaign type or a new one. Direct creation shows the folder and any campaign template. Plain notes omit type and place. Keep an unavailable parent visible by name until the DM clears or replaces it. A form previews its destination as the DM edits it. |
| Entry filter (`creature_filter`) | `FilterBar::new(id, &Filter, \|\| choices, window, cx).entries("spells").on_change(\|&Filter, window, cx\|)`, `FilterBar::menu_id(&id)` | The Filter menu (a submenu for each fact, the challenge's Lowest and Highest rows), a chip for each chosen value, Clear filters. `choices` runs only while the menu is open and gives an `Arc` the caller keeps. `.facts(..)` limits the facts shown. `.search_actions(actions, count)` puts World’s search choices in the same menu. The button counts chosen facts and typed filters together. Use `Clear filters` to clear the chosen facts. Edit typed filters in the search field or menu. Use `chip` for a search filter and `remove_label` for the equivalent menu action. The chip shortens long values and shows the full text on hover. The caller keeps the filter |
| Menu layer | `menu::layer_for(&id, content, window, cx)` with `menu::open_popup(id, window, cx)`, `menu::is_open(&id, window, cx)`, `menu::any_open(window, cx)`, `menu::close_open_popup(window, cx)`, `menu::on_inner_escape(&id, f, window, cx)` | A menu that code opens (a row's right-click menu): draw the layer after its element while `is_open`. A layer with levels of its own gives, as it draws, what Escape closes inside it first (`on_inner_escape`); the root's Escape (`escape_open_popup`) closes the layer when that closes nothing |
| Layer menu | `LayerMenu::new(id).top(element).item(MenuItem::keyed(id, words).heading_before(words))`, `.on_row()` inside a row, `.at(point)` for a menu at the pointer | A menu of choices that code opens (a row's right-click or Shift+F10, a question after a roll): draw it while `is_open(&id)`. It has the kit's keys, outside press and Escape. `top` is a line over the choices; `heading_before` starts a section with a muted heading |
| Section (`section`) | `Section::new(id, title, open).focus(bool).blocked(Option<reason>).on_toggle(\|&bool, window, cx\|).child(..)` | A `Strong` title after a caret. With `on_toggle` the caller keeps whether it is open; without it the section keeps that under its id, starting at `open`. See [Sections](#sections) |
| Quiet section | `QuietSection::new(id, title).default_open(bool).child(..)`, or caller-kept `.open(bool).on_toggle(\|&bool, window, cx\|)` | A caret and muted `Small` words that open what most readers skip (Technical details), at a page's end. It keeps its own open state, unless the caller gives `open` and `on_toggle` (to build a costly body only while it is open). `.children_when_open(\|window, cx\| ..)` makes a costly body only while it is open, with the section's own state |
| Dialog (`dialog`) | `Dialog::new(id, title).child(..).action(safe).action(commit).action(Button::destructive(..)).on_escape(f).present(window, cx)` | Use for modal tasks only. The safe choice comes first and takes keyboard focus. Put the commit next. Leave `L` before each destructive action at the end. The title and actions stay visible while long content scrolls. Use `.wide(width)` for comparisons within the window insets. Keep platform dialogs native. A picker can give its list the keyboard with `.initial_focus(handle)`. Tab and Shift+Tab stay inside it. A menu opened in it draws above it |
| Message (`outcome`) | `Message::new(Tone::{Info, Success, Warning, Error}, words).small().whole(id, words).detail(element).action(control).after(element)` (`whole`: the words are a fitted form; the whole words are its name and hover) | Keep Dismiss beside the words within `LIST_MEASURE` when it is the only control. Give `action` a control such as a button, Undo, link or menu. For a changed file, use `copy_draft` then `draft_choices(keep, discard, risk, choose)`. The kit puts reload before overwrite. The kit aligns the first quiet action with the text when it wraps and keeps `L` after the words when it fits. Use `after` for the reason an action is blocked. |
| Footer messages (`messages`) | `kit::messages::lines(id, scope, lines, kit::messages::handler(cx, \|root, press, window, cx\| { … }))`, `kit::messages::message(id, scope, line, on_press, small)`; use `lines_in(id, scope, lines, Room { width, widths }, window, cx, on_press)` to fit Undo labels to the footer. Keep `UndoWidths` in the window state to reuse measurements | Use `PlainLine::key_by_choice` for a warning that can move when another appears. Kept results use their ticket. See [Messages and results](#messages-and-results) |
| Status (`status`) | `Status::new(glyph, word, color).icon_color(c)`, `status(&Status)`, `status_link(id, Status).hint(..).on_click(f)` | Measure one line with `Status::link_width(window)`. Icon, word and colour; a status link's word is underlined. See [Status, HP and facts](#status-hp-and-facts) |
| HP (`hp`) | `hp::readout(hp, max, max_role: Type)`, `hp::readout_in_slot(.., slot)` (the maximum's slot as measured, for a line fitted by measured widths), `hp::bar(hp, max, temp, width)`, `hp::word(hp, max) -> Option<(icon, word, Hsla)>`, `hp::temp(temp, Type)`, `hp::hp_color(HpState)`, `hp::current_color(HpState)` | Measure current HP with `hp::current_type(hp, max)`. The run uses the same `hp::emphasize(state)` rule at its own scale. Colour is never the only sign |
| Portrait (`portrait`) | `portrait(Option<&Path>, name, size) -> Div` | A round picture, or the name's initial on a quiet disc |
| Empty state (`empty`) | `empty_state(glyph, title, body, Option<action>)`, `empty::with_link(glyph, title, (before, link, after), action)`, `empty::beside_form(glyph, title)`, `empty::steps(buttons)` | An empty pane or page: icon, serif title with no full stop (`Nothing planned yet`), purpose and one next step, at the top with normal padding. Keep punctuation with a link. Omit the invitation to create while the creation form is open. Separate first steps by `L` across and `S` down. Each button fits its label. A form fills the pane up to the reading measure and can set a smaller limit. A page’s own empty state comes from `pages::page_empty(page, …)`: its body starts with the page’s purpose line (`Page::purpose`, one line per page), and the no-campaign state uses the same line |
| Page header (`title`) | `page_header(title, Option<context>, Vec<title::Action>)`, `page_header_with(title, Option<AnyElement>, actions)`, `title::planned_header(heading, actions, last_column, extra_rows)` | Use a text context, a status or a custom heading such as the session picker. The header includes the rule and `L` below it. See [Title lines](#title-lines) |
| Scroll (`scroll`) | `scroll_column(id, content)`, `scroll::scroll_column_with(id, &ScrollHandle, content)`, `scroll::sideways(id, content)` | Use `.fit().reading()` under a fixed heading for a short passage that can grow. The column keeps its bar's lane whether or not the bar shows: its content ends one lane before its right edge, so nothing moves when the bar comes. The bar shows whenever the content runs past the column (not only while it scrolls) |
| Virtual list (`virtual_list`) | `uniform_column(id, &UniformListScrollHandle, count, visible_rows(cx, \|root, at, window, cx\| Option<row>))`, `measured_column(id, &ListState, \|at, window, cx\| AnyElement)` | A long list that builds only the rows in view, in a column that keeps its bar's lane. `uniform_column` when every row has one height (Library entries, Timeline events); `measured_column` when rows have their own heights (Packages' column, the run's arrivals; a page list of such rows is a key list's `keys.measured`; `splice` the `ListState` when the rows change). Keep the handle or state in the page's GPUI state, and give it to `ListPlaces::keep` with the rows' ids |
| List place (`list_place`) | `root.pages.lists.keep(&PlaceKey::new(list, campaign).view(&view), &handle, count, \|row\| Some(RowKey::of(&id)))`, `kept_column(&mut root.pages.lists, &key, gap, rows, \|row\| id, window)` | The row at a list's top, kept by the window for each list, campaign and view (Lists and rows). `kept_column` is a scroll column whose scroll the window keeps; a row's id is asked for only when the place needs it. Use `ListPlaces::splice` when folding a branch in a measured list so its top row moves with the splice. |
| Key list (`key_list`) | `Keys::new(count, page, \|root\| &mut root.pages.…list, \|root, row, window, cx\| …)`, `keys.field(search_field, cx)`, `keys.list(id, name, root, row_height, \|root, row, window, cx\| Option<Row>, cx)` (it marks each row `listed`; the row says whether it is `selected`), `keys.list_of(id, name, root, row_height, rows, cx)` (rows the caller makes whole, such as a package's entries with their boxes), `keys.active(root)`, `keys.act(root, row, window, cx)`; a page's list adds `.rows(\|root\| Rc<RowIndex>, \|root, id\| commands)` (its rows' objects as a `RowIndex`, built once when its rows change, or kept for an `Arc` of rows by a `KeptIndex`; and the commands of an object by its id: `RowCommand::keyed(RowAction, words, act)` or `RowCommand::menu(words, act)`) and `.start_at(open_id)`, and draws with `keys.fill(…)` (it fills its column), `keys.measured(id, name, root, &list_state, row, cx)` (rows of their own heights), `keys.strip(…)` (equal-width horizontal choices with wheel, swipe, scrollbar and arrow keys), or `keys.column(id, name, root, rows, window, cx)` (a few rows made whole, as tall as they are: Lookup's recent entries, the Library's sections); `.opens_as_it_moves(total, \|root, row, window, cx\| …)` opens each row as the arrows reach it (Lookup's results); `keys.set_active(root, row)` makes a row active and brings it into view, while `keys.track_active(root, row)` sets it without scrolling. Use `keys.suggest(root, row, reveal)` for a ranked default. A refresh can change that suggestion until the DM chooses a row. `keys.page_key(root, keystroke, window, cx)` gives the list a key the page heard while nothing had the keyboard (the Library's page area); `.rows` takes any `RowIds` (a page's own index of its rows, such as the Library's `ListRows`); the page keeps a `KeyList` in its GPUI state and calls `reset()` to clear the active row when starting a new list or search | Every list of a page (World, Timeline, Party, the Encounters ledger, Sessions and its templates, Library and its sections, Lookup's results and recent entries, Packages and a package's entries, the run's creature search, the encounter creature search), and a long list with a search (an Add menu's names, Packages' needed entries). A row is `listed` only with the mark a key list gives (`keys.listed()`, a `kit::Listed`), so a list of listed rows is a key list. The design lint counts the ways around it (`list-row-by-hand`): a page's pressed `Row` that is not `listed`, the mark made by hand (`Listed::by_hand`, for a list whose keys another part owns), and a page's own column of rows (`uniform_column`, `measured_column`); the allowlist names each exception. At most one active row (the `selected` one) and one Tab stop for the list. Up, Down, Page Up and Page Down move the active row from the search and from the list; Home and End from the list. Enter and a press on the row act alike. Space in the list does the same unless `toggle_on_space` gives it a separate checkbox action. `keys.field` gives the search the list's keys only while no input method composes, and lets every other key reach the field. Keyboard navigation brings the active row into view. Refreshing the list keeps the scroll position. Tab leaves the list. Bound rows take no focus of their own. With `.rows`, the active row belongs to its object: when the rows change it follows the object, and goes when the object went; a row with no object (a heading) is no stop. A copy receipt ends when its link changes. A command reaches its object by id, never by a row number, so it cannot reach an object that moved into the row; the page offers nothing for an object that went. A page finds an object's row only in its `RowIndex`, never by a scan. The row keys are one table (`ROW_KEYS`): Ctrl+C copies a `[[link]]`, Delete removes (with its Undo or its question), each where the row has that command. Shift+F10 or the Menu key (from the list, or from its search on the active row) and a right-click open one menu below the row or above it when space is short, with the row's commands and their keys. A row with no commands opens none. Ctrl+click or a middle click opens the row's object beside, in Lookup, where it has that command. A control inside a row (a link, a button) keeps its own Enter and Space: the list's keys act only while the list itself, or its search, has the keyboard. While the list or its search has the keyboard, the active row has the focus ring inside its edge and the list has none |
| Key table (`key_table`) | Use `kit::key_table::actions! { pub(super) Action, KEYS { Next [Chord::Plain("n")] => "Next turn", } }` for one row per action. For several rows per action use `KeyRow::new(action, chords, words)` in a constant slice. Use `key_table::find(KEYS, key, modifiers, ctrl)` in a key listener, or `key_table::bindings(KEYS, \|action\| vec![(Box::new(…), Some("Context"))], cx)` for GPUI actions; `Section::new(heading, KEYS)` (or `Section::in_mode`; `Section::in_field` for a text field's own keys) in the page's `key_sections` | Keys as tables: each row an action, its chords (`Plain`, `Shift`, `Ctrl`, `CtrlShift`, `Alt`, `CtrlAlt`, `Digit`, `CtrlDigit`, `AltDigit`, `Arrows`, `ShiftArrows`, `OneToNine`, `CtrlAltArrows`, or listed-only `Click`) and its words. A key exists only as a row: the dispatch or GPUI's bindings and the Keys panel read the same rows; a part that dispatches its own keys (a DM screen tile) still names their real chords. The design lint refuses a hand-made `KeyBinding::new` outside a part's own context, and `KeyBinding::load` outside `key_table`. `gui::keys` holds the common and navigation tables (`APP_KEYS`, `PAGE_KEYS`) and each page's sections; a test refuses one keystroke in two rows that are live together on a page (`key_table::clashes`: rows of two modes, or two places of the keyboard, never are; a text field's own rows, bound in its own deepest context, meet only that field's other rows; the app's Escape and Ctrl+Z rows are the order of every press of those keys (`Section::orders`), so one page row of such a key under them is no clash, and two page rows are) |
| Panes (`panes`) | `Pane::fit()` for a form above a separate reader, `Pane::new(id).header(..).footer(element).flush().child(..)`, `Pane::form(id, &scope).child(..).messages(lines)`, `Pane::editor(id, &scope, header, body).messages(lines)`. Use `.note_column()` for the Session draft, the Notes panel, World notes and file repair, and the open Library entry. The pane fills the width its neighbours leave. They own the splitters. Keep the Notes panel’s gutters inside its Undo scope with `.inset()`. Use `.fixed()` when the body owns its scroll or `.scroll(&ScrollHandle)` for a tracked column. Use `.scroll_ruled(&ScrollHandle)` for a tracked column with a foot rule. `ListDetail::new(id, ListSize::new(key, width, min..max), list).detail(reader)` | Task columns with splitters; messages in the footer. `ListSize` keeps the DM's width after a restart (`library_entries`, `world_list_panel`, …). A saved column is the harness target `column <key>`. Every `Pane`, every column of `ListDetail` and `EdgeColumn` (`pane_step::column`; the design lint keeps the split primitives in `panes`) and every Undo scope's surface is a pane for F6 and Shift+F6 (`kit::pane_step`: the panes go in the Tab order of their first stops; F6 gives back the control it left in a pane while it is still a Tab stop there, else the pane's own focus, else its first stop, never a splitter). F6 waits while a raised layer shows: every raised layer starts from `menu::raised`, which marks the window (`layer::raised_drawn`), and the design lint keeps the layer's shadow there. See [Panes and footers](#panes-and-footers) |
| Form layout (`panes`) | `FormLayout::new(width)`, `.groups(first, second)`, `.groups_width()` for a fixed save row, `FormLayout::pair(first, second)`, `.with_instructions(fields, instructions)`, `.settings(first, second, together, scroll)` | Use groups for a single scroll, pairs for related fields and settings for two groups that can scroll separately. Pass the settings layout’s scopes to the groups before calling `.draw(first, second)`. |
| Undo (`undo_key`) | `UndoScope::new(id)`, `scope.surface(element)`, `scope.surface_in(element, "Context")`, `scope.surface_claimed(element, "Context", claims)`; `Undo::new(&scope, order, Button::quiet(id, words), press).blocked(Option<reason>).fixed_width()` | The one Undo control: the Undo icon, its press by click, Enter or Space, and by Ctrl+Z where the keyboard shares its scope, with `Ctrl+Z` after its words while the key presses it. A kept result's Undo comes from `kit::messages`, which makes one. See [Messages and results](#messages-and-results) (Ctrl+Z) |
| Edge column (`edge`) | `EdgeColumn::new(ColumnId, Side, natural, min..=max).page_keeps(px)`, `.width(room, cx)`, `.render(room, content, window, cx)`; `edge::column_width(key, cx)`, `set_column_width` | A side column with a splitter on its inner edge. It follows the window until the edge moves. Use it for the rail, the side panel, the run's panel, the package list on Campaign → Packages, the Timeline's open event (`timeline_detail_panel`). See [Columns and side panels](#columns-and-side-panels) |
| Layer (`layer`) | `layer::attach(container, &id, match_width, \|widest, tallest\| element)`, `layer::room_start(lane)` / `room_end()` | Where a raised layer opens (menus, drop-downs and popovers use it). A part that owns a room other than `Pane` and `EdgeColumn` wraps its children in `room_start`/`room_end` |
| Card preview | `markdown::card(words, width, height, hits, window)` | Use the reader’s source positions for a clickable excerpt. Keep only complete lines, with an ellipsis when more follows. See Crossing in the gallery. |
| Markdown (`markdown`) | `markdown(id, source)` / `Markdown::new(id, source)` | Every Markdown document, including links in table cells. Use `markdown::image_preview` for a standalone thumbnail. Its target can exceed the picture’s native size. For a read-only passage, keep `markdown::Excerpt::new(document, bytes, scroll)` with the visit and version of the text. Pass it to `.excerpt(Some(&excerpt))` to reveal the passage and mark it briefly. The note editor uses `on_missing_link` to open the picker at the source byte. See [Reader parts](#reader-parts) |
| Nav (`nav`) | `NavItem::new(..).detail(..).selected(bool).on_click(f)`, `NavToggle::new(..).hint(..).on_click(f)` | The rail only: icon and word, an accent bar when selected. A toggle (Lookup, panels) has its own `Open` word, so it is not read as the current page. Its accessible name is its word alone, and open is its expanded state |
| Tooltip (`tooltip`) | `.with_tooltip(words)` on an element with an id (`WithTooltip`), `tooltip::tip(words)` | Hints and blocked reasons. Use `tooltip::beside(bounds, words, cx)` to leave the next rows clear and `tooltip::anchored(id, words)` to keep the hint clear of its control. Use `anchored_named(id, words, name)` to check its bounds in tests. A keyboard row uses `focus_tip(words, name)`, or `on_focus` for a separate Tab stop. Its hint follows the visible part of the row and disappears when the whole row scrolls away. The caller decides when to show it. |
| Target | `kit::named_target(element, role, label)`, `kit::target(element, test_name)` | Give a custom control a role and a label the harness can also find. Use `target` only for test names, such as ids or layout markers. |

### Menus, drop-downs and choices

- For a picker backed by a `ChoiceList`, use `kit::picker::Indexed::new(read)`. Return the
  revision and index together, or `None` when the index is unavailable. The picker searches
  the index and reads only visible rows. Duplicate names show file paths by default.
  Use `excluding` to leave out one key, `place_label` for numbered duplicates, `icon` for a
  row icon and `row_at` for live details. Use `preview` to show a destination for a choice
  and an entered name. It keeps any detail that distinguishes duplicates.
  A custom search can reuse `PickerRow::choice`.

Each window keeps which menu, drop-down, popover or picker is open, and its dialog, in its own layers
(`kit::layer::of`, by the window's handle), so there is no open flag in a page's state, and a layer open
in one window is not open in another. `kit::menu::any_open(window, cx)`, `open_popup(id, window, cx)` and
`close_open_popup` exist for keys. A new GPUI global is listed in the design lint (`Global for `): a
window's state does not go in one.

- A click on another visible menu trigger closes the first menu and opens the second.
  Other outside presses only dismiss the layer. They leave data and splitters alone. Each open layer
  marks the place it covers (`menu::dismiss_outside`, the kit's layers and the note editor's link picker), and the
  root takes the press before any control hears it (`menu::press_outside`). A close by a key (Escape, or Enter or Space on a choice) gives the keyboard back
  to what had it when the layer opened; a close by the pointer leaves it where the pointer put it.
- A menu trigger reports whether it is open. A closed drop-down or picker reports its full
  chosen value. On hover a menu row shows a `selected_mark` edge against `raised_hover`.
- A menu's keys (`MenuButton`, `Dropdown`, `StatusMenu`): as it opens, its chosen item, else its first
  enabled one, has the keyboard. Down and Up move over the enabled items and wrap at the ends; Home and
  End go to the first and last. Page Up and Page Down move one view with one row of overlap,
  taking account of headings and blocked choices. A letter or digit goes to the next enabled item whose words
  start with it. Enter or Space acts and closes the menu. These keys come before a page's own keys
  (the Library's Up, Down and Space). A blocked item takes no keyboard. The row with the keyboard comes
  into view as the menu opens and after each key.
- A menu knows each choice by its identity, never by its place. A choice of the app's own words is
  its words (`MenuItem::new`, `Dropdown::new`); a choice of the DM's data is its object's id
  (`MenuItem::keyed(id, words)`, `Dropdown::keyed(id, name, [(value, words)], chosen)`), so two
  encounters of one name stay two choices. An open drop-down gives each key one element id for
  both the row and its keyboard focus. Reordering or renaming a choice keeps this id.
  Two choices of one menu with one identity stop a debug
  build. When the choice with the keyboard leaves the list (a sync removed it), the menu closes before
  a key can act on the choice in its place.
- A menu item may show the key that does the same outside the menu (`MenuItem::key`, `F2`): faint
  `Small` at the row's end, as a button's key.

- A layer opens under its trigger, or above it when it does not fit below and there is more room above.
  It stays inside the pane body (above a pinned footer, clear of the scroll bar's lane) or the side column
  that holds the trigger, else inside the window. When a form does not scroll, a menu can open over results in the spare
  space below the last field. The rail's campaign menu can extend across the page.
  Other menus stay clear of splitters and scroll bars. For a header above a scrolling column,
  use `kit::layer::scroll_room` around both. It reserves the bar plus the column’s inset. A column
  with its own layout can bracket its triggers with `scroll_room_start` and `room_end`.
  A long layer scrolls inside itself, and in narrow room its words wrap. Keep the menu’s
  scroll bar clear of the choices. Show the thumb only when more choices are out of view.
  When a row scrolls out of view, hide its hint, including the full text of a clipped label.
  Enter or Space brings the focused row and its hint back. Press again to choose it.
  Try the Kind list in the kit gallery.
- In Keys (F1) and D&D Beyond roll history (Alt+R), show a scroll bar only when the rows
  do not all fit. Use the existing right padding so the text and controls stay in place.
- Plan menus can use the draft below the scroll view. With two editors, keep
  Add menus over the left editor and row actions over the right editor
  (`kit::layer::body_height_start`). Stay clear of both scroll bars and the splitter.
- On Session, keep the title picker and the view selector over the first column. Align Record and
  its consent with the draft, even on a second line. The comparison picker stays in its reader.
  [Measure both recording states](#recording-and-processing) before drawing the header.
  Include Show party when the party bar can be hidden. Keep the actions together below the
  title when they fit there. If they need more room, move Templates, Show party and Play
  beside the title when the session number still fits. Give the title editor a full line.
  In tight space, drop the leading icons beside the title and shorten Return to play and
  Stop recording to Return and Stop. Keep their full names for hover and keyboard focus.
  Open the More menu over the column under its button (`kit::layer::column_menu`). Over a gutter or a
  strip narrower than the session list minimum, use the nearest column clear of its scrollbar.
  In a wider strip, let the menu text wrap.
- A menu is never wider than its room. A menu that opens at a place rather than a control (the note
  editor's link picker at `[[` or `/`) keeps the same room, side, width, keys and close rules. Its owner
  opens and closes it. The note editor keeps a page of commands below `/` when it fits.
  Creation forms use up to `FORM_WIDTH` inside the editor’s scroll bar. When space is short,
  scroll the choices or NPC fields and keep the NPC actions visible. A note field of a few
  rows uses the surrounding form’s height. A section tile uses the visible grid inside its bars.
- A menu of several submenus (the creature Filter's facts, M0051) shows each submenu as a row of the menu
  with the fold caret before its label. Its choices open under the row, inside the menu, so none lies over the next row
  at any width. Each row opens and closes on its own, so a press moves no row above it and the pressed row
  stays under the pointer (G1b). The rows scroll in the menu when the open ones are taller than 60% of the
  window. Each row tells a screen reader whether it is open, and Tab reaches each row and then its open
  choices. Each checkbox uses the caret column. Keep the count visible. When a value needs more room,
  shorten it with an ellipsis and show the full value and count on hover and keyboard focus.
  A click inside keeps the menu open. A click outside it closes it. Escape closes the last opened
  row first, one per press, and the menu when none is open. The rows open again as the DM left them.
- One submenu in a menu (Move to) uses `S` horizontal padding, `Body` type and
  `Read` height. It ends with the icon set's muted caret (`icons::NEXT`).
  It opens at the right of its menu when it fits inside the pane with `S` to spare, else at the left. In a
  pane too narrow for either (a 316 px column), it opens below its own row (above it when it does not fit
  below), so it never covers the row that opened it and the parent menu stays reachable.
- `Keys::rows` gives every object a menu button. For a mixed list, use
  `Keys::row_menus(index, target, commands)`. The same target decides which rows get
  a button and which object receives the command. The open menu keeps that object's
  commands if rows move. A page can override individual parts and keep the other defaults.
  For example, Inventory uses `TreeRow::compact` for closer spacing and
  `Keys::rows_with_controls` for its own Add button and quantity controls.
  It keeps the tree arrows, row selection and keyboard commands. Use `indexed`
  when the list has no commands.
  Reserve the same width at rest, on hover and on selection. Show the button on the active
  or hovered row. By default, the row paints one continuous hover or selection fill behind the arrow,
  name and `⋯`. Brighten only the icon under the pointer. The arrow and menu have separate
  targets. Neither opens the row. The list keeps its one Tab stop. Right-click, Shift+F10 and the button
  open the same commands for the same object. The menu stays clear of the row on either side.
- A row menu is a quiet `⋯` at the right end of the row's content (never at the pane's edge when the row
  is narrower than the pane), named `More actions for <name>`. It holds Remove and Delete. It opens under
  the `⋯`, and ends at the `⋯`'s right edge when it would cross the pane's splitter or scroll bar.
- A note under a menu choice (why it is blocked, or what it does: `Already first.`,
  `Clear the results first.`, `This run is open.`, `This recording is in use.`) starts at the choice's
  words, ends `S` before the menu's edge and wraps there. The menu takes its width with the note. A
  blocked reason never spreads its words, as justified text does.
- A choice of a menu, drop-down or list shows the check (`icons::OK`) in a fixed column when it is
  selected. Every choice keeps that column, so every choice's words start at one x. Radios, checkboxes,
  toggles (`Button::selected`) and tabs (`Segmented`) are other parts. A blocked choice shows its reason
  under its words and takes no press or keyboard focus.
- A choice never takes more width than its column gives. In a column it takes the column's width; on a
  line it takes its words' width, at most the rest of the line. A menu is as wide as its widest choice,
  and never wider than its room. Fixed choice words are the app's own. Words from the DM's data (a name,
  a path, a title) wrap at word boundaries. Only a word wider than the menu's room ends in an ellipsis,
  and the accessible name keeps the whole label. A menu item marked `one_line()` uses the available
  width before cutting its label. It shows the full label on hover and keyboard focus.
- A drop-down is a field-like control with the chosen label (cut at its end, whole on hover and in its
  accessible name), a caret and `Read` height. The `Dropdown` part owns the font of the chosen value
  (regular `Body`, also for editable and empty values); callers give no weight. A short chosen label may
  show in the control while the menu, hover and accessible value keep the whole label.
- A drop-down's list opens under it (above it when it does not fit below, ending above the field's
  caption, so it never covers the words that name the choice), as wide as the control, inside the body
  that owns it. A list taller than its room scrolls inside itself. A short room shows the whole rows it
  can hold. Below one row, the list closes and gives the keyboard back to its control. Rows are at least
  `Read` height and wrap their words inside the list. Groups of choices have a rule between them
  (`All`, then `D&D 2024` and the packages). One command may follow the choices below a rule
  (`Add campaign`).
- With the keyboard: Enter or Space opens the list on the chosen row; the menu's keys above move, and
  the focused row is always in view; Enter or Space chooses; Escape closes. Focus then goes back to the
  control. A blocked trigger (a `Dropdown` or a `Picker` with `blocked`) is still a Tab stop and still
  opens, by a press or a key: its reason is the first line of its layer, in muted `Small`, and every
  choice and command under it is blocked, so a press or a key chooses nothing. A picker's layer holds
  only the reason. So the DM on the keyboard reads why, as the DM with a pointer does. The reason is
  also its hover and its accessible description; `lock_when_blocked` shows a lock in place of the
  caret. The rule lives in the trigger part (`menu::ChoiceFrame`, `menu::blocked_reason`).
- A header above a split gives a drop-down the list pane's current room; it cannot widen the part's
  room. Timeline's header menus open below on the control's row, with the part's height cap and inner
  scroll.
- Words on hover alone are a tooltip. A tooltip of typed lines (a `Strong` title, `Body` words, a muted
  `Small` detail, words with their own colours) is up to 360 px wide and shows on hover and while the
  control has keyboard focus. Its lines are also the control's accessible description.

### Buttons and actions

- Use regular type for secondary and quiet buttons. Quiet actions use muted words at rest and
  full text colour on hover, keyboard focus or selection. Keep the focus ring and blocked reasons.
  Use `Button::row_add(id)` for Add on each search result or suggestion, with the object in its
  accessible name. Keep form submissions distinct. Keep an icon when it identifies an action in a
  list or shows a direction. Omit one that only repeats the words.

- Use `Button::width(window)` to plan room for the configured button. It counts the frame,
  padding, icons, shortcut and any reserved label. Use `leading_width(window)` for the first
  button in a toolbar. Add only the spacing between controls.

- A button is never wider than the room it is given. In less room it gives up its keyboard
  hint, then its words (its icon alone, centred), then its icon. Nothing paints outside its frame.
- Put one or more actions at the text edge in `button::line`. The row aligns each new line as it
  wraps. A bordered button starts with its frame. A quiet button starts with its words and keeps
  its padding and icon in the gutter. Actions on the same line stand at least `S` apart.
  Use this for World's `Make NPC` and `Make location` and the choices for an armed action in a run.
- Where a splitter or scroll area leaves no gutter, use `button::flush_line`. It removes the
  leading padding of quiet buttons so each target fits. Use words alone there, as in Lookup's
  `New NPC` and `New location`. After a field or at the right edge, use `button::inline_line` to
  keep the buttons inside the group with their usual padding.
- All three rows give each action `Button::fit`. A label wider than a whole line ends with `…`.
  Its accessible name keeps the whole label. Once a frame cuts it, the hover also shows the
  whole label unless it already gives a hint or a blocked reason.
- Start a row of actions and other content with `button::toolbar(first)`. Add fields, counts or
  status after it. Use `button::inset_toolbar(first)` to reserve space inside a clip for a quiet
  button's padding and icon. Use `Button::leading_width(window)` to measure the space that the
  first button takes after the text edge.
- End a form with `button::form_actions(cancel, commit)`. Use `inline_form_actions` to keep
  the pair together beside a field. A destructive choice comes last, `L` after safe choices on
  the same line. For a reason or preview between the actions use `form_with_hint` as described
  in [Inline creation](#inline-creation).
- An action whose words must all show (a repair that names a file, World's
  `Make <file> a separate note`) wraps its words in its room and grows taller, with its own padding,
  border and target. Words that fit stay on one line.
- A blocked button, section heading, checkbox or switch stays in the Tab order. Hover or keyboard
  focus shows the reason. The control keeps its accessible name and gives the reason as its description.
  The focus ring and the reason stay at full contrast. Enter, Space and a click do nothing.
  For one blocked control, also show the reason beside it in `Small` words, then an `L` gap before
  the next action. For Copy and Compare in the Library toolbar, follow the [reader rules](#entry-reader-rules).
  `.key("N")` shows the key beside the word.
- A split button is a default action, then a caret menu for other actions.
- Use a bordered secondary button for `New …` in page headers. On the [Session page](#preparing-a-session),
  keep `New` quiet beside the title and give the border to `Record` or `Stop recording`. Other header actions
  are quiet. Only one accent-filled primary action can be visible. Keep `Next turn` primary on the live Run page.
  On other pages, give the main task priority. Keep `Next turn` and `Back to fight` secondary in the strip. A status link, such as `Running · Round 2`, opens
  its state. An on toggle uses `selected`, its word and an icon or check, without accent fill. Use red only
  for an action that loses something. Keep Delete and Remove in row menus.
- Every focusable kit control is a Tab stop with an accessibility role and name (`role` and
  `aria_label`; a button's hover words or blocked reason is its description): Button, Link, CheckBox,
  Tab, MenuItem, ComboBox, Dialog, Menu, Splitter. A blocked menu item is not a Tab stop. A
  page element that the DM can press needs the same: a kit part, or `kit::focus::tab_stop` (`focus::stop`
  where no window is at hand) with `.role(..).aria_label(..)`. `tab_stop` is the one place a Tab stop is
  made. It tracks the handle, draws the ring and brings the control into view. A filled primary
  uses the dark `Ring::OnAccent`. Dark surfaces use `Ring::Border` or `Ring::Edge` for a part
  with its own border. Toggles report both on and off. The design lint counts a ring or a
  `.focusable()` written anywhere else (`ring-by-hand`).
- Tab and Shift+Tab move the keyboard out of a `TextEditor` and type nothing, so the keyboard is never
  caught in a field of several lines. A caller whose words need a tab sets `indent(true)`: then Tab and
  Shift+Tab indent and outdent, and Escape, then Tab or Shift+Tab, moves the keyboard on. In Markdown
  source (`markdown_source()`) and in the note editor, Tab and Shift+Tab in a list item nest it or move
  it out, and Escape, then Tab or Shift+Tab, moves the keyboard on there too (the note's Markdown keys).
- A link has the `Link` role and is at least 24 px high. A word narrower than 24 px keeps 24 px of width
  from the link's own minimum size, never from spaces in the text: the word starts at the text edge, the
  underline covers only the word, and the next item starts after the whole target. So two short links
  side by side never share a press area. An icon before the words is not part of the underline: it is
  its own glyph, as in a status link.
- Use `IconButton::history` for Back and Forward in the rail and Lookup. Give their hints
  on hover and keyboard focus. The rail names the destination. Lookup names the direction
  and says which history it uses. A lone arrow elsewhere needs a word (the lint’s `arrow-label`
  rule). A step up to the parent shows the
  back arrow before the destination, such as `Recordings`, `Events` or `Party`. The accessible
  name can add the direction. A control that crosses pages says `Open in Library` for an object
  and `Open Settings` for a page. Use `Back to fight` to return to a live fight.
- An action that opens a form or question before it can commit ends in `…` (`Button::opens_form`).
  Keep immediate actions such as Add folder and moving a single session to Trash free of that mark.
  Give an overflow button the name `More actions for <object>`.
- The back link starts the Encounters editor's toolbar (R38). The arrow precedes the destination's
  name (Encounters, Plan or Session), which is also the accessible name.
  While a draft holds the editor, that draft's reason follows the link
  in muted `Small` words (R35): its long form when it fits, else its whole short form, never wrapped or
  cut. Both forms fit from the narrowest pane (316 px, `PANEL_MIN_WIDTH - 2·M`) up. The drafts that hold
  it are a fixed recipe for each editor: the group, or the encounter, then a creature open beside it.

### Text fields

- Use `TextField::with_browse(id, configure)` for a folder field. The field gives up width
  first. The secondary **Browse…** button stays beside it with an `S` gap. The page sets its
  name, density, blocked reason and action, and decides how to store the chosen path.

- A field has an accessible name and at least a 24 px target. Numbers are left-aligned, so the caret
  stays off digits. Placeholders use faint `Body` words.
- A form input or a fixed number of editor rows uses a well and a hairline edge. An editor that
  fills its pane uses the surrounding surface without an outline at rest. This includes the
  height-limited package repair pane and the read-only recording comparison. Both styles keep the same inset
  and show a 2 px focus edge (`field::frame`). Focus moves nothing on the page.
- The caret is 2 px wide (`field::CARET_WIDTH`) in the focus colour, in every field the kit draws, so the
  DM finds it on an empty line from a seat. gpui-base draws a 1 px caret that cannot be changed, so the
  kit draws its own over it (`field::caret_mark`); a part that shows a text area adds the mark.
- A press in a one-line field belongs to that field. It does not select a row around it.
  Use `kit::row_control` for a control inside a clickable row. Releasing on the rest of
  the row cancels the press.
- A one-line field is `CONTROL_HEIGHT` (30 px) high, a button's default height, so a field and the button
  beside it share a top and a bottom. Its words start `S` inside the edge, where a drop-down's do
  (`XS` in a `tight` field: an amount, dice).
- A field's id says whose text it edits. The kit keeps a field's caret, selection and text Undo under its
  id, so the id comes from the object the field edits: its `Uuid`, or a run's participant by the run's id
  and the participant's key (two runs never share a participant's field). Never a bare text, a path, a
  name or a place in the layout: a save or a rename changes those while the DM types. A field that edits
  one object of many (an event, a session, a member, a picker of an entry) is never a field that exists
  once. A layout change (one or two columns, a form that opens above it) never takes the field's focus,
  caret or selection. Two live fields never share an id.
- When the program or another object replaced the field's text, its text Undo is dropped, so another
  object's words never come back through Ctrl+Z.
- For a field whose owner can change between frames, use `TextField::on_replace(cx, …)`. The owner
  checks the old words before it takes the new ones. A stale edit ends the field's history.
  Give completions to `suggestions(names)`. Choosing one replaces the text in one step and gives
  the keyboard back to the field.
- A caller does not rewrite the bound text while the field has focus (a trim, a format, a clear). Keep
  the typed words while it has focus and store the cleaned value.
- A field's own edit of its text (a command typed in it takes its words out, words go in at its caret,
  the page adds words to the open note) keeps its Undo history, so Ctrl+Z goes back through the edit.
- The app's own write into words that the DM may be typing (the Notes panel's part of a note) keeps the
  DM's Undo steps under it, each with the app's change, so Ctrl+Z takes back the typing and keeps the
  app's words. When the change cannot reach a step, the history ends at the write, so Ctrl+Z never takes
  the app's words out. A change that the field's owner did not make (a reload of an outside edit) ends
  that history. The session note is the exception: its draft keeps one history for the note, and the
  app's own write is a step of it (see [Notes panel](#notes-panel)).
- After a step of the run, the DM's next words in that note start a paragraph of their own: when the
  first key typed is at the end of a line that has words, the page puts a blank line before it. That break
  is part of the DM's typing: it is in the same Undo step as the words typed with it, and Undo removes it
  with them. A key that is itself a line break needs none; a caret the DM moves (a key or a press), a load,
  any other write or another session ends the pending break; a `/` typed as that first key opens the link picker.
- A list filter says `Find <thing>…`. Library and Lookup say `Search <scope>…`.
  A `TextField::search` reserves room for Clear at its right edge even when empty.
  Use `clearable` for a specific accessible name. Disabled fields have no Clear action. Escape clears a focused filter first,
  then closes the picker or panel. Lookup’s own Clear also closes its reader.
  Clear and Escape empty a local filter and keep the keyboard in the field. Lookup uses
  `clear_with` because Clear also closes its result and Escape belongs to the panel.
  When changing the words can help, `design::no_matches` says `No <things> match. Try fewer words.`
  When a scope or filter can hide a match, offer to search more widely or remove the filter.
- An editor that grows with its text has a fixed frame (the field's well, its hairline and an `S` inner
  margin) at the whole width given. The text and its scroll lane are inside the frame, and the frame and
  a save row under it share their outside right edge. When the text does not fit, it scrolls inside the
  frame, and the save row and the footer stay in view. The text view keeps at least 64 px (ruling L3). A
  focused editor keeps its caret in view after a new layout (narrower or shorter). A caret that the DM
  scrolled away from stays where it is. A newly selected note opens at its top. A place that the app
  wrote (a note's rewards) comes into view, centred, once for each event, never every frame.

### Fields and help

- All form labels are sentence-case muted `Small`. Use `Group` for group headings and `Label` capitals for compact captions and columns. A
  heading over one input is a field label.
- Help under a field or a section is muted `Small` words that wrap at `READER_MEASURE`, whatever the
  pane's width. A row's own detail line is not help: it is part of its row.
- A value that something needs now (a setting that blocks processing) is the field's warning: the
  warning icon in the warning colour and the words directly below the control, before the field's help.
  The field's controls carry the warning as their accessible description, so it is said when the empty
  field takes the focus. A missing value is never muted help (round 31 SR4/AR4).
- A field block adds `L` from the last line of its help or error to the next thing, so help never reads
  as the next field's. A caller adds no space after a field.

### Editable numbers

- A value that the DM can change has − and + beside the number in a bordered well. A value without a
  stepper is read-only, so the two never look alike.
- A modifier shows `+2` and `−1` with a true minus (`design::signed`) and reads back either form that the
  DM types (`−3`, `-3`, `+2`, `2`). Every typed signed number goes through one reader,
  `design::parse_signed` (a run's initiative fields, Arrivals' totals, a typed roll, a
  tracker's Amount, World's initiative). A run's Amount has its own reader, `dock::Amount::read`: a leading sign
  is the verb (`+5` heals 5, `−7` deals 7, `=20` sets current HP to 20), a number or a sum (`3+4`) keeps the
  pressed key's or button's verb, and words it cannot read stay in Amount with the reason in place of the
  dock's second line until they change. A press whose verb the sign contradicts (Damage on `+5`) is refused
  the same way, so a heal is never damage. A number field keeps digits, `+`, `-` and the true minus
  (`design::number_char`), so the DM can type what the app shows. A field never drops a sign from what was
  typed: `3−5` stays as typed and reads as nothing, so no other number is applied.
- A count that can reach the thousands (`Stepper::grouped`) shows its digits grouped (`1,000`, as
  `design::count` writes them) and reads back what the DM types with or without the commas.
  `Stepper::change` shows a change (`+3`, `−1`). Its steps skip 0. A review keeps a
  typed zero for correction and explains why it cannot be applied. `Stepper::signed` shows a modifier
  (`+0`, `−1`).
- The well keeps the DM's words while they type: an empty well, a lone sign or a number out of range
  stays as typed and never jumps back to the old number between keys. Each valid whole number is the value at
  once, or with `Stepper::on_enter_or_leave` only on Enter or when the well loses the keyboard, so a
  running fight's typed number is one command, one Log line and one Undo step (Run's Correct tab).
  Linked sheet edits wait for the same actions. Keep invalid words in the well.
  Show `Enter a whole number.` for unreadable input and the allowed range for a
  number outside it. Leave room for the caret and the warning. When an action needs
  confirmation, use `Stepper::review` to keep rejected words with the proposal and
  block the action. This includes Hit Dice in the short rest draft and counts in
  party inventory, even when a filter hides the stack. By default Escape restores
  the accepted number. A form can supply `on_escape` to handle the press itself.
- Up and Down in the well step the value, as + and − do. Keep wheel and touchpad gestures for
  scrolling, even when the well has focus. A scroll must never change a value on a linked sheet.
  Start a step at the valid number on screen, including a pending edit. Two presses before the next frame are two
  steps, and a step never passes the largest or smallest number.
- At a limit, − or + is disabled. Give the limit on hover, keyboard focus and in the accessible
  description. An enclosing lock's reason comes first.
- The D&D Beyond sheet panel uses steppers for every value that Splat can send. In each of its blocks the
  labels share one column (the widest label plus `S`), and every well has the widest value's width
  (`stepper::well_for`), so each − and each + share an x.

### Sections

- Put the fold caret at the left edge of a heading, before its title and count. It points
  right when closed and down when open. Use `kit::FoldHeading` when the whole heading
  toggles the section. The kit keeps the caret in the same column as titles change.
  If the title is editable or contains links, give the caret its own target.
- A section's header, including a quiet section, tells a screen reader whether it is open.
  It is closed at first, and then stays as
  the DM leaves it, under its id. The id keeps its state when the title changes (a count, a state word).
  A section may start open the first time it is drawn (Add from D&D Beyond with no folders, an empty
  campaign list's form, a short list of lines), and its owner may open or close it during a search.
- A list whose rows open in place (a sheet's spells, each a fixed row with its name and its facts) draws
  the body under the row at the row's edge.

### Title lines

A title line holds a title (and its context) and its actions, placed by measure, never by a fixed width.

- Name the subject once per pane. When the DM compares two session notes, put each note’s
  number and title in its own heading. Repeat the subject on a control only if the DM could
  mistake which note it affects. Keep the target clear in the accessible name.
- The actions follow the title when all fit on its line, the first one's icon `L` after the title. Else
  they all sit on one row under the title, when that row fits. Only when it cannot do the rows wrap at
  whole actions, filled from the left. The title and its count go first; the actions get the width they
  leave, so the count is never cut. A title with no actions that is wider than its line wraps clear of the
  close icon (issue #567).
- Every action keeps its word, at most 20 characters, so it fits whole in the narrowest pane (a side
  panel at its minimum). There is no icon-only or hidden action. An action may show its key. An action
  whose word does not say all it does has a hover hint (`Open in Library` says "This campaign’s own
  entries, in the Library"). A blocked action shows its reason on hover and keyboard focus.
- At the right end of the title's own line, however the actions are placed, stand in this order: a plain
  status, a `⋯` menu, a view toggle, a close icon. The title and the actions keep clear of them.
  - A plain status (a draft's `Saved` or `Unsaved`, a built-in template's `Read-only`) has the room of the
    widest status that the line can show, so a change of its word never moves the actions. It is not a
    control.
  - A view toggle changes what the page shows beside it. It leaves the data alone.
    Use an icon with an accessible name and show the hint and key on hover.
    It tells assistive tools whether it is on. The keyboard reaches it after the actions and before the
    close icon.
- A form's or a detail's own title takes the `Heading` type. What the title is may stand before it in
  muted `Small` words, `XS` from the title (a Timeline event's `⚔ Combat`, or its icon alone for a day).
  Its accessible name is the name, never the icon's glyph, and an icon alone says its name on hover.
- Put frequent page actions after the title. Keep status, the menu and Close at the end.
  Keep actions that apply only to one open detail in that detail’s header. Put infrequent actions in its menu.
  Timeline keeps `Copy link` there and ends the header with `Close details`.
- A link action (Party's `Connect D&D Beyond`) is a text link, at least `XL` wide and one `Read` control
  high, so it stands level with the actions beside it; it has no icon, key or lock (M-Y0.2). A menu action
  (the Library's quiet `Packages`; World's secondary `New ▾` with `+`) is a menu button in its action's
  weight, its caret after its word. While it is blocked it is disabled with its reason, and an open menu
  is not drawn. A status link (`3 files need fixing` in its tone) is the last piece and opens its menu
  under it. A second status link that acts when pressed (World's `N notes cannot be read`) follows it.
- When the line spans several panes, each of its menus keeps inside the column under its control.
- A page's own header is at least a `Scan` control high, then a rule and `L` (`page_header`). Its
  actions follow the title and its context. When present, Reload is the last header action. `Open in Library` says on hover what it opens.
  Never repeat the campaign name.
- A side panel's title row is a title line with its close icon.

### Inline creation

For a new session, template, World note or Library entry, put the fields first.
Use `kit::button::create_actions`. Give it the file path or the reason to wait. It shows
`Will create …` or the reason above the actions, and blocks Create for the same reason.
Put quiet `Cancel` or `Discard draft` before `Create <thing>`. In a focused creation form,
Ctrl+S follows the same checks as Create. A single-line name also takes Enter.
Do not submit a form from a different pane or save an entry behind a form.
Characters and encounters use their full editor from the first field. Keep the editor’s
save row in place through the first write so that it stays in reach on long forms.

In Settings, put Add or Save and the way to leave above the campaign fields.
Use the following order for Add folder, Create package and Register a copy in Manage packages.

- Give each field its help. Put choices such as `Choose for this campaign` before the last field.
  Keep a side action such as `Browse…` with its field. A field may hold its hint in place of its
  caption. Its label is then its accessible name.
- Under the last field and its help, use `button::form_with_hint`. Put quiet Cancel or Clear at
  the text edge when there is something to cancel. Keep the named action at the right edge.
  Between them show the `Small` reason the action is blocked or its preview (`Will create …`).
  Reserve room for the tallest reason at this width even when the reason is empty, so typing
  moves neither button. Keep the preview on one line. Shorten a long path at its start
  (`Will create …/modules/copper_coast`) and keep the whole path on hover and in its accessible name.
- In Library's `New entry` form, give Folder the full line. Follow its help with the reason
  creation is blocked or a preview (`Will create …`). Shorten the path from the front and keep
  the whole destination on hover. Put quiet `Cancel` or `Discard draft` and primary `Create entry` together on the
  final line, in that order.
- Disable a side action only with its reason. Use the reason for its description and hover
  and show it on the action line.
- The form takes the width of its column, never past the clip. A side action that does not fit
  beside a field goes under it. Cancel that starts a line holds its words at the text edge.
- A text field may offer suggestions: while it has the keyboard or its words change, a menu under it holds
  those that contain its words, and a press fills the field. The DM may still type anything. Escape closes
  a chosen suggestion first.
- Enter in a field presses Create when nothing blocks it. Escape presses Cancel when it shows, except
  in Library's `New entry`. There Escape hides the form. A typed name or folder keeps a draft for
  this campaign. A change of kind or destination alone does not. `Discard draft` or a successful
  Create ends the draft. During composition the input method takes Enter and Escape.
  Keep focus in the field so the text lands there. After Create, move focus to the new object
  or back to the form if creation failed.
- The Create action keeps its words while the DM types. Help under a choice or field has `L` before the
  next field's label. Creation and copy fields share one right edge. Save rows keep their commit at the
  right edge.

### Lists and rows

- Use `Row::bind(&keys, at, cx.weak_entity())` for a custom row that opens on click or Enter.
  This gives the list the keyboard and calls the same action for both. `Keys::list` does this
  for each row it draws. Use `Row::listed(keys.listed())` alone for a row with a different
  click action or no click action.
- Use `two_line_row` for a title and a short detail. For custom content, use
  `list::two_lines(title, detail)`. `list::title(words, selected, terms)` shows the selection
  and marks search terms. `list::detail` keeps a leading warning or error icon whole while
  the page fits the remaining words.

- Use `kit::Pager` for a list with several pages. Give each section a stable key.
  Keep Previous and Next in that order, then the count. Disable a direction at its end
  and give the reason on hover and keyboard focus. Omit both buttons for one page.
  Put the controls above rows that can change height or in a fixed pane footer.
  A page turn must not put a different action under the pointer.
- A list row has a fixed height, or a least height when its words wrap. It paints hover in the current
  frame.
- A row's states stand apart: hover is a fill, selected is a stronger fill and a `selected_mark` bar at the
  row's start (`kit::Row`, or `kit::selected_look` for a row that is not a `Row`; `MARK_WIDTH`), and the
  current turn is a blue fill, border and bar. A selected turn row keeps its turn look, with the mark
  beside the turn bar. The design lint counts a selected fill written by hand outside the kit
  (`selected-fill`).
  The fill alone cannot carry selection: faint words on it keep 4.5:1, so it stays near hover, and the
  bar meets 3:1. `tokens::row_states_stand_apart` holds the floors (hover on the page, `raised_hover`
  on the raised surface and selected on hover at least 1.1:1, the current row on selected 1.2:1, the mark 3:1 on its fills).
- A list whose rows hold facts and actions puts its actions in one column `L` after its widest facts
  (I6). Spare width lies after the actions, never between the facts and the actions. When the widest
  facts, `L` and the widest actions do not fit a row, every row keeps its actions at its far edge.
  A row's line breaks and height never depend on the action column. Creature search is the exception.
  It keeps Add at the far edge and wraps all actions under their facts at the text edge together
  when space runs out.
- Wrapped actions place by one rule: they never leave the room; beside a value they wrap to the first
  action's edge; under a name they start at the indent; wrapped rows stand `XS` apart, a control tall
  each. An action wider than a whole row takes a row of its own and cuts its words there. Hiding an
  earlier action moves no focus.
- A group heading belongs to its first row and stays whole with it. It has no space above it where it
  starts its column.
- In Trackers, keep the Due heading with the first notice. Separate notices with a hairline.
  For a notice with words alone, put `Done` and its menu at the right and let the words wrap beside
  them. If there are rolls, results or proposed changes, put the actions on their own line at the
  bottom right.
- A list item's mark (a bullet, a number, a task's box) stands in its own column. Each level is one step,
  the mark ends at the words' left edge, and the words wrap at that edge: a wrapped line never starts
  under the mark.
- A table row has fixed cell widths and a hairline, for Markdown tables and sheets. It has no stripes. Its
  height follows its text.
- A block cut at the edge of its column shows a hairline where the column's rows stop. A row is never cut
  between its lines while a footer ends the column. A focused row that a new edge would hide scrolls whole
  into view. Tab, the arrows, Home and End reach rows that are out of view: the row comes whole into view
  and its control takes the focus.
- A row whose object has unsaved work or a kept draft ends with one quiet mark (`Row::unsaved`,
  `kit::unsaved_mark`): the draft icon in the `unsaved` tone, named `Unsaved` for a screen reader and on hover.
  The object's title line shows the same mark. One function of the object's owner answers for the row, the
  title and the leave question, so they cannot differ: `Library::unsaved_entry` (entry rows and the About
  row ask it through `note_unsaved`), `world::Reader::unsaved` by note id (recovered fields, Status words, kept
  Status words of a note left, Log line, text; `Splat::world_note_unsaved` asks both readers),
  `Sessions::unsaved_note` (a note whose write waits for the DM; an autosave that has not run
  is not one) and `ByHand::unsaved`. The Encounters list never shows beside an open encounter or group, so it
  has no mark.
- A list keeps its place (`kit::list_place`, its data in `design::list_place`). The window keeps, for each
  list, campaign and view, the row at the top of the list by its id and how far into it the view starts.
  The view is the one value the page makes the list from (the Library's `ListQuery`, the Timeline's
  filters), so every filter and search has a place of its own. A visit to another page, another campaign
  and back, a change of the notes while the DM is away (a sync, a note added above) and a rebuilt list show
  that row at the top again, to the pixel, while it is still there; a list at its very top stays there, so
  rows that came above show; a new view starts at its top. A page's trail keeps the place too: the
  Library's Back shows the list as it was with the entry. A page gives the part its rows' ids one at a
  time (`ListPlaces::keep`, or `kept_column` for a column whose rows are all built) and keeps no scroll of
  its own. The chosen row is the page's own state, by its id. A pane around such a list does not scroll
  (`Pane::fixed`). A quiet frame asks for one or two row ids; only a changed list looks for its kept row,
  once. When a measured tree folds, `ListPlaces::splice` updates the top row position without
  searching the list. The window keeps 256 places; the least recently used leaves first.
- A long list that builds only its rows in view and is walked by the keyboard (a search's matches) is a
  key list (`kit::key_list`): one Tab stop, one active row that the arrows, Page Up, Page Down, Home and
  End move into view, and Enter or Space acts on it. When rows move after a fold or a data refresh,
  keep the keyboard on the same object without scrolling to it. This also applies to open pickers and
  Lookup results. Use `KeyList::replace_results` when the source restores the chosen row from a new
  set of results. Only a new search or an explicit open scrolls to the choice. When resizing changes
  the column count, keep a visible active row in view. A page does not keep a second active row or scroll
  for such a list. Every list of a page uses `kit::Keys`. F1 shows navigation and how to find actions.
  Shift+F10, the Menu key and a right-click show the selected row’s commands and shortcuts when it has
  any. On rows that support Lookup, Ctrl+click or a middle click opens the object beside the page.

- A row's Copy link command uses `KeyList::copy_link`. Keep the `Copied` confirmation beside the
  copied object for two seconds. Use `kit::Copied` for a Timeline event, thread, recording folder or roll result.
  Use `Button::copied(bool)` for a text button. It keeps the action’s accessible name and
  reserves the wider of its label and **Copied** so nearby controls stay in place.
  The page checks which object and revision the receipt belongs to.

### Status, HP and facts

- A status is an icon, a word and a colour. `Recording` paints only its record icon in the `recording`
  token, and its words and time in the text colour (R5). A status link opens where the DM can act. A
  status that wraps starts every line after the first at the word, never under the icon.
- A slot for a value that changes in place is as wide as its widest example or its widest status. A wider
  value is cut with an ellipsis. It never pushes the next control.
- A stat tile is a sentence-case muted `Small` label over a large value, with no box.
- HP has fixed slots and a separate temporary HP. Every displayed HP fraction is compact (`62/62`),
  through one formatter (`design::fraction`). Stored text and service payloads keep their format.
- Headings add their own space: `L` (`XL` for a serif `Section` and a `Name`) from the item before, none
  when first in their column, and `XS` under them, so a heading belongs to what follows. In a row a
  heading adds none. `Group` uses sentence case with a muted nonzero count and no rule. Serif `Section`
  headings belong to readers and stat blocks. `Panel` is a panel's, form's or band's own title in
  `Heading` type and the text colour (Combat sync's `Short rest`, the run strip's `Round 3`). A status
  heading starts with its icon and is all in the state's colour, named by its word
  (`⚠ Hit points conflict`). `Name` is a sheet's own name in `Display` type beside its picture (Party).
- Space between two things is one step of the scale (`XS` to `XXL`). No other amount exists. A reader's
  block quote is set in by `L` for each level. The default indent for a tree with fold buttons is `M` per level.
  In a narrow pane, use `S` or `XS` for the whole tree to keep room for names and draft marks.
  Compact inventory groups and other outlines use `S`. Stop indenting after six levels.
  A line that keeps one height while what it shows changes (the Sessions record line while its
  recording runs) takes its height from tokens, never from its content.
- `design::number` right-aligns digits. `design::count` writes `1 entry` and `2,108 entries`; zero gives no
  text, and empty unit words give only the number.

### Columns and side panels

- The rail, page lists and panels have a splitter on their inner edge: a band `SPLITTER_WIDTH` (10 px)
  wide, as tall as the column. Tab gives it focus, shown by an accent line. Left and Right move its edge by
  `L`. Home restores its natural width, which follows the window again; a double-click on it (both
  presses on it) does the same, through the same function. Save changes across restarts.
  A blocked drag or arrow keeps the previous setting, including automatic width.
  Give each splitter an accessible name (`Resize Lookup column`) and show its keys on hover. A column keeps the page's room (`page_keeps`, `RUN_LIST_KEEPS`). Content next to it
  reaches the column's edge, with its text measured inside it.
- Lookup, Trackers and Notes use one saved splitter width. On the first load use the previous
  Lookup width, or the Notes width if the DM resized only Notes. A menu or dialog takes Escape
  first. Give the active field on the page its own Escape before closing a side panel.
  The Encounters editors give Lookup a smaller default when it shares the page with creature search.
- A pane that can hold an action at its text edge keeps a gutter at least `L` wide, so the target never
  reaches a column splitter. The World page's centre has an `L` left gutter for this.

### Panes and footers

When a detour closes, return the keyboard to the control that opened it if it is still
visible. Preserve a deliberate move to another control. A pointer press can move focus
before it opens a field. In that case, return to the note being edited in that pane.
Following a link in a World note gives the destination text the keyboard. A Session
reference opens beside the draft without leaving the draft. Back, Forward and page
shortcuts restore the last control for that note in this window and campaign. A reader
may have rebuilt its editor. Use the current editor at its remembered selection.

Use `kit::status::page_notice` for a file warning, pin result or session banner below the page.
It has a raised background, a hairline above it, `M` at the sides and `XS` above and below.

- Every result, reason and notice that comes and goes sits in its pane's footer, one footer for each
  pane. A page whose body cannot show draws its message as the page's content, at the empty-state place,
  not in a footer. The footer is absent when it holds nothing.
- The body's top never moves. Below short content the footer sits `S` under it and is as tall as what it
  holds, up to the pane's end. Else it is pinned at the pane's bottom and holds up to one third of the pane
  (ruling Q-c). A foldable repair section with consequences for each choice (`Pane::review`) can
  use up to half the pane. Folding it gives the room back to the body.
- When content goes on below the room, a hairline marks the footer's top edge, so a cut line reads as a
  list that goes on. A footer below a short body has no hairline. Nothing in the body takes a press under
  the footer or in the `S` above it.
- Beyond its room the footer's words scroll inside it, beside a lane kept for its scroll bar. It is one
  focusable group named **Results**. Its children give the messages in order. Tab reaches each control in it, scrolled into
  view, and then the group. The arrows and Page Up or Page Down scroll it while it has focus, and the wheel
  scrolls it. Its words sit `PART_INSET` (the focus ring's width and a hairline) inside its edge, so the
  focus ring never crosses a letter.
- A body control that gains the keyboard scrolls whole into view above the footer, with its whole field
  block (caption, control, help, error) or its action's help line. One owner: the window notes, once
  per frame, that a key moved the keyboard (`focus::note_focus`, from the root); in that frame only the
  control with the keyboard, through `focus::tab_stop`, draws one canvas that asks to be shown (a text
  field asks through gpui-base). A frame where the keyboard stayed builds no such canvas. A page's reveal
  (`reveal::ask`, `reveal::revealed`) is an ask too, taken after any input. Every kit scroll takes asks
  through `scroll::takes_asks` (`scroll_column`, `scroll_column_with` and so every `Pane`, `kept_column`,
  a layer's frame, `sideways`, the screen's tab strip): the nearest scroll around the ask moves once per
  frame, from that frame's bounds (`scroll::show`), and a later ask in it wins, so a form's reveal wins
  over the ask of the field it opens with. The ask covers the control only; its caption, help and error
  are not part of it yet. The pane checks this again when its
  room changes or the block changes, and scrolls only when the block is not whole in view. Nothing moves
  while the pointer presses, holds or releases in that column. The DM's own wheel is never pulled back. A
  block taller than the view is never pulled to its top by a click.
- Room that an act will fill is kept before the act (ruling R30). While a field whose act writes a Log
  line is open (Status, Place, Home base, Part of), the body keeps room under the note for one new Log entry
  (`L`, a Log heading, `S` and two prose lines), plus `S` and two `Read` controls for a result line and
  its Undo. When the keyboard comes to the field, the field, that room and the growth come into view
  above the footer together. So nothing moves at the act.
- Give a leading quiet action room in the gutter for its padding (`S`) and any icon.
  Where there is no gutter, keep the target inside the clip with `button::flush_line`.
  A press on a splitter or a scroll lane belongs to that control (ruling R19).
- The pressed control stays under the pointer through the one change its press makes to the content
  above it (Trackers).
- A header that must not scroll is drawn before the pane.

### Messages and results

The data is in `src/design/` and the drawing in `kit::messages`. A page builds `Messages` as it would for
any footer (`let frame = PaneFrame::new(); let mut messages = Messages::new();`: a kept line borrows the
frame, so no line outlives the frame it was made in), then calls `messages.into_plain() -> Vec<PlainLine<A>>`. `RowMessages::into_plain()`, `KeptLine`,
`FaultMessage` and `Notice::into_plain()` give one `PlainLine<A>`. An owner that feeds both a footer and a
save row writes to `impl plain::Sink<'f, A>`. A view with its own choice look (a banner) takes
`plain::ChoiceForm`. The kit draws the lines (`kit::messages::lines`), in the one order
(`outcome::footer_order`).

**Who and what first.** A message's words start with the thing it is about and what happened to it
(`Sable Harrowgate’s sheet did not take the long rest: …`), so a line that a small footer cuts still says
them. A group is counted (`5 sheets`); only the items that need the DM's act are named.

**Typed messages.** A caller gives data, never a tone, a closure or an action:

- `Done`: a finished change, success tone, words `<Verb past> <object>.` and its Undo
  `Undo <verb> <object>` from the same `Verb`.
- `Said`: a finished change in the domain's words, success tone; the named escape for a result that is
  not a verb and an object. A reviewer checks its Undo verb.
- `Notice` (`Notice::new`: info tone; `Notice::warning`: what an act will cost, before it, in the warning
  tone). A notice is never an error; an error is a fault.
- `FaultMessage`: its tone comes from the fault's `Severity`: `CannotRead` and `NotSaved` are errors,
  `NeedsFixing` is a warning. A fault's kind decides its severity in one place.
- `Offer`: something the DM may do now about a kept entry (the Library's link offer): words in the info
  tone, at least one choice, no Undo. It is never a success-tone `Said`, since nothing was done yet.
- `Outcome::Refused` is legacy and counted (`design::results::STAGED`). A refused act is a `Refusal` on
  its entry (ruling M7).
- In a body, outside the footer, where the thing stands: `banner` (a notice that came by itself at the
  top of a body), `row_fault` (a fault at its row), `PagePlaceholder` (the fault of a page or section
  whose body cannot show, with its repair choices), `BodyMessage` (a notice, a fault, or a finished change
  said where it happened, with no Undo; the Run's header notice and setup warnings, a group row's
  faults), `PlacedResult` (a finished change at its place, with its Undo, for an owner that keeps that Undo
  with its data: a Session plan row removed from tonight; a result line that keeps one `Read` control's
  height so nothing below moves, M0561), `BodyFault` (a fault that the DM repairs where it is; each
  `Repair` bordered on its own line; `BodyFault::whole` gives a cut value's whole sentence on hover and as
  its description) and `FormOpener` (a fault whose one choice opens an inline creation form in its place,
  the Library's `Register a copy`). `BodyMessage::compact` is a row message's size: `Small` words with
  the tone's icon and bar, its choices in one band after the words, and no help or lock reason lines.

**Words.** Words are a `Sentence`. `sentence!` checks the template when the program compiles: a capital,
number or value first; `.`, `?` or `!` last; curly apostrophes; no code word such as `identity`, `cached`
or `keyring`. Words from outside the app go through `Sentence::outside`, which adds the end mark and the
capital (it leaves the first letter alone when the first word is a path or a file name). A message that
names a file or a path uses `Sentence::outside_after(lead!("Changed on disk:"), text)`. A file, folder or
program that the system refuses gets its words from one owner, `splat_content::file_fault`: what Splat
could not do (the act is kept with the error where the call failed, `Failed`), the file, the cause from
the error's kind (no permission, not found, a folder in the path is a file, ends early, disk full or
read-only, in use by another program, not UTF-8 text) and the recovery. An unknown kind adds the system's
own words last, in brackets, without the error number. The owner names a file by `shown`: a campaign path
as given, an absolute path by its file name only, so no computer path reaches a campaign file. The design
lint counts a `map_err` or a match arm that turns a file, temporary file or process error straight into
words (`raw-io-error`). The escapes never rewrite words: the DM's own text, `(os error 13)` included,
shows as written. A fault's words
have one form, `<name> · line N: <Cause>` (`fault_words`): the cause starts with a capital, and `line`
stays lowercase (R36). Choice words that hold the DM's data are `ChoiceWords` (`choice!("Repair {}",
name)`): no `String` is ever a whole label. When the line is short, every object is cut to the same number
of letters (at least three) with `…`, never the fixed words, and the action is named with the whole words.
A choice may give shorter forms of itself (`ChoiceWords::or_shorter`): a form gives up a whole part, never
a piece of one. `clippy.toml` lists the escapes (`Sentence::outside` and the macros' helpers); each use
carries one reviewed suppression on its innermost function, counted for its file in
`src/design/lint_allowlist.txt` (`ban-allow`).

**Undo.** Undo comes first, quiet with its icon, its words at the message's words. Its words are typed
(`UndoStep`: a `Verb`, an optional object, and the joining word from the verb's table, `Verb::join`), so no
caller writes Undo words: `Undo discard of Bridge Ambush`, `Undo remove Take seal`, `Undo tick`. A change's
Undo names the field by its name on screen when one field changed, else the note (ruling R16). Its
accessible name and hover text give the complete action. When the result identifies the change,
show `Undo` and any detail needed to tell two actions apart. Keep the full label available to
keyboard and screen reader users. A result whose object comes first (`“…” ticked in Horn Rings.`) is
`Done::new(Verb::Tick, …).object_first().within(name)`.

**Ctrl+Z.** Ctrl+Z presses an Undo only when the control that has the keyboard and the Undo share one
explicit scope (`kit::UndoScope`): no shared scope, no act. A focus surface (a pane, a column, a tile's box, a
side panel, the run strip, a form) takes part only through `UndoScope::surface` (or `kit::Pane::scope`), and
an Undo only as a `kit::Undo`, which takes its scope when it is made; `kit::messages` takes the scope of its
lines the same way, so a result drawn away from its surface (a DM screen tile's result in the shared footer)
keeps its surface's scope. Nothing is derived from the nearest pane or the page. The key presses the
newest Undo of the keyboard's scope, as a press on it does: the same press, so the same refusal and its
reason when a file changed since. Where the keyboard is: a control inside a surface, that surface's scope
(the innermost); the page itself (no control has it), the innermost surface that the last press
on the page landed in (a press on a menu or a dialog does not count); else none. A text field, a note editor
or an open find bar keeps Ctrl+Z for its own edits; an open menu, dialog or other layer takes none; the Run
page claims the key while the run runs (`UndoScope::surface_claimed`): the run's one Undo, and no other
there. A held key acts once until it comes up, and a key for a page or modal state that the last frame did
not draw acts on nothing. Scrolling a result out of view keeps its place in the Undo order.
If the newest Undo is outside the view, the first Ctrl+Z reveals it. Briefly show
`Press Ctrl+Z again to undo.` beside that result. Press Ctrl+Z again to use it.
A waiting Undo keeps the key and takes no action. The Undo the key presses shows `Ctrl+Z` after its words, by its
button's element id, so two views of one result never both show it; a measured Undo (the run's header) keeps
its width and shows its own `U`. Every Undo is a `kit::Undo` or a kept line drawn by `kit::messages`: the
Undo icon anywhere else is the design lint's `undo-by-hand`. Ctrl+Shift+Z does nothing here: no Undo leaves
a Redo.

**Choices and locks.** Choices follow `L` after the Undo on its line when all fit, else on the lines under
it from the words. A `Choice` is bordered, a `Primary` filled, a `Lose` red with exactly `L` before it, a
`Link` a link. A message may hold one primary choice, the act the DM most likely takes next, where nothing
else on the screen is primary (a recording alert's `Record again`, the record line's `Start recording`, an
empty Notes panel's `New session…`). A choice may say what pressing it does (`Choice::help`, ruling M8): one
help line `XS` under it, painted, never only on hover, and also its accessible description. The next safe
choice starts `L` below that help. A message whose choices have help draws each choice on a line of its
own; a red choice stands exactly `M` below the line before it. `MessageChoice::Dismiss(Lost)` is the close
icon, at the right end of the message's first line; `Lost::TypedWords` records a `Done` with its Undo
(ruling R3). An Undo or a choice may carry a lock: `.blocked(reason)` for as long as it is drawn, and
`.locked_when(condition, reason)` for a lock that comes and goes, which keeps the reason's line while it is
open so nothing below moves (ruling R29). A locked control is disabled, with its reason as its description
and in muted `Small` words on a line of its own at the message's words. A locked Undo keeps its place. A
locked control gives no press. In Library and Sessions, a draft blocks Undo of a separation when
the note ID or the file path matches. If the draft’s ID is unreadable, every separation Undo waits.
Changes to a session’s number, title or date count as a draft even after leaving the form. Show `Save or discard this draft to undo.` Check again on the press.

**Presses.** A press is a `Press { id, ticket }` (`PlainLine::press_undo()`, `press_choice(at)`). The id is
the caller's kind of action. A kept line's ticket reaches only the entry that the line showed: an Undo
goes through `undo::press` with the current scope (campaign or folder), an offer through `use_press_by`.
A hidden, replaced or ended entry is `Gone`, so nothing changes. A kept line's controls take their ids from its ticket, so a result that comes or goes
above it moves no focus onto another result's control.

**Order.** One function sorts every footer and every save row's messages (`outcome::footer_order`): the
newest failed answer to the DM's last act first (one for each footer; ruling Q-x). When that act was a
press of a kept line and the footer grows down, the answer stands directly under that line, so the line
keeps its place under the pointer. Then a refused attempt kept on its result while it is the newest answer
(ruling R42); then results with a live Undo, newest first; then reasons (Save's reason, a parse error, a
disk failure); then other notices, then results with no Undo, newest first. Standing lines (faults,
warnings, reasons, notices) never move for an answer. A state word stays on the save row. A fault that
belongs to one row stays on the row.

**Many results.** Show the latest kept result with its Undo. Fold earlier results under
`N older results` in the footer. Build the earlier messages only when the DM opens that section.
List them newest first, each with its own Undo. Keep warnings and errors visible.

**Kept results.** `Results<Owner, T>` (`design::results`) is one store for each kind of kept result (a
result with Undo, an offer). A page whose kinds each hold one result keeps one mark store for them, with
the data beside it behind one boundary that changes data and mark together (Encounters' `KeptResult`;
Library's `LibraryKept`).

- **Undo.** An act with Undo is an `undo::Act` in an `Undos` store (`design::results::undo`): its object,
  one `stands` check, an optional `waits`, and `put_back`. The same `stands` ends the act at a change
  (`undo::changed`) and answers the press (`undo::press`). A refused press keeps its answer on the line,
  also through the change that caused it, until the next act on the object (`Undos::end`,
  `undo::answered`). A change to another object leaves the act, also in the same file. The ready acts are
  `ItemAct` (one item of a list: a piece table, or a `Vec` of structs), `FileUndo` (whole files) and
  `Swap` (a value in memory).
- A whole-file action keeps the `FileAct` that the guarded write returns. It holds the files, their exact
  bytes before and after, and any warning. Undo reverses the changes while those bytes match. A later
  write to one of its paths, or other bytes there, ends it; a read error keeps it, and Undo checks the
  files again. A result for part of a file checks its own part, so a change elsewhere leaves it in place.
- The older entry points (`undo_by`, `undo_in`, `undo_or_refuse`, `record_held`, `sweep_files`,
  `sweep_slot`, `sweep_marked`, a `FileResult`) go when their last caller moves to `undo`. The design
  lint counts their calls for each file (`old-undo-path`).
- `record` at the action issues its order, and the entry keeps it, so a draw cannot issue one. A new
  action of the same owner ends its earlier result. Each kind says what each end event does to it
  (`Ends`: the owner changed, the disk changed, its press). An Undo leaves the store only when it works.
  A result shows only in its owner's scope (campaign or content root).
- The store's `revision()` advances at every change that a view reads, and never at a read. A view keeps
  a `Projection` of a result (its words, tone, Undo, lock and choices, with no ticket), made again only
  when the revision, the owner key or the owner's inputs changed. Only `Results::present` with the live
  store turns it into a `KeptLine` with its ticket; it refuses a projection from another store, revision,
  key or input (ruling L9, `docs/design/retained-results.md`).
- A kind that ends by itself declares `Kept::LIFE`, is recorded with `record_timed` (which asks for a
  repaint at its end), and ends in its owner's update (`expire`). No reader and no footer reads the clock.
- An owner that must revise its own result on an event that is not a press (a rest's result drops a
  dismissed fault, M0543) records it with `record_held` and revises with `revise_held`: only
  that entry, never a newer one of the same owner. No revision goes by owner.
- A refused act's answer is a `Refusal` (`design::results::refusal`, ruling M7): an act that failed and
  changed nothing (Start fight, Continue fight, Carry over, the plan's scenes, links and run files, a
  tracker's acts and its history, Add to fight). It has three parts, each a bounded enum whose words the
  part writes: what was not done to which thing (`FailedAct`, `Thing`), why (`Cause`, which alone gives
  the tone, R41: a file or folder that cannot be read or written is an error; a change, a missing or
  replaced file, a place another file now holds, or an app rule that the act did not meet is a warning),
  and one next step (`Recovery`; R45: the act is not offered again). The words are
  `<act>. <cause>. <next step>.`: `No fight started from Shrine of Cinders. Splat cannot read the file of
  Cinder Wolf. Fix Cinder Wolf in Library first.` At a tracker's own limit, and when Continue fight or
  the Undo of an ending is refused after the fight's encounter was deleted, the DM's only choice is not
  to act, so the answer ends at its cause (`Refusal::at_limit`, rulings M13 and M15; counted). A tracker's
  refusals take their cause from `splat_campaign::trackers::Refused`, which holds names and no words. A
  name is a checked `Name`, never blank; an encounter's rows are `Rows` (`the 2 Cinder Wolf rows`).

**Per-change cache.** `Memo`, `Memos`, `Revised`, `Revision` and `Measure` (`design::memo`) are a cache
keyed only by revisions. A revision advances only on a stated change: `Revised::revise` when its closure
returns `Changed::Yes`, `Revised::set` when the new value differs. A pointer address, a frame count or an
input epoch is not a key. A fitted or measured text is kept with its owner's revision and a `Measure` (its
room, font, the theme's font generation and the display scale), never a hash of its content. An owner
with many rows keeps one entry for each row in `Memos` and drops the rows it no longer shows with
`retain` (ruling M6).

### The run's lines

- The run's first line holds the round, the current turn's name, `Add` and `Next turn`, fitted by one rule
  (`design::turn_heading`). Ruling R22: in a line that holds a name, a key letter gives up its room before
  the name is cut: `’s turn` gives way first, then `Next turn`'s `N` and its room, then the name's words
  (whole words, then the first word's letters). With Lookup open the letter does not show and its room
  goes with it. The fit is chosen again only when the data or the metrics change.
- On other pages, show the encounter and state in the run strip (M0274, M0275). Use the turn
  colour for the current name and the next colour for the next name. When the turn has reminders,
  show them on a button that opens the full list, as in the live header and Fight tile.
  The turn reminder list can extend beyond the tile so all owners can be read.
  Use their count when they do not fit. Keep the next name when space permits and keep actions
  whole. Give the current name more room as the window grows. Give it priority over the next name. Shorten it first by words and then by letters.
  Keep its first letter and copy mark. Hover and accessibility give the full text. Label the strip’s Undo action `Undo turn`. Open roll history below the strip.
- The plan's Add strip keeps Fight, Group, Scene and Rest beside Add. The `More to add` menu
  holds Day, Travel and Major event. Below 380 px of row space, omit the four leading
  icons and keep each button's label. The strip stays on one line.

### Other parts

- Drag (`kit::drag`) is the one way a page moves a row or brings a thing to a place with the mouse, and
  always a second way: every drop calls the same function as a key path or a menu item. `drag::source`
  gives an element the grab cursor and a payload; a thing that cannot go now gets `None`, so it shows no
  grab cursor and starts no drag, and its hover or name says why. During a transfer, a `drag::Ghost`
  shows its icon and name in `text` on a `raised` plate with a `rule` hairline.
  When the object itself moves, `drag::in_place` leaves the pointer clear and calls the page
  once as the drag starts.
  `drag::target` takes one kind of payload: `accepts` says whether this drag lands there, and while one
  that lands is held over it, its `Mark` shows where: `Into` outlines the target in accent, `Before` and
  `After` draw an accent line at its top or bottom edge. A mark takes no room, so no row moves while a drag
  passes. A drag that does not land shows no mark. Its release does nothing unless the target gives
  a reason (`drag::target_with_feedback`). Escape during a drag ends it, and nothing is dropped
  (`drag::escape`, the first step of the window’s Escape order).
- An entry of a list (a Library row, a Lookup result) drags as itself: `Row::drags` gives it a
  `drag::Entry` (`lookup::EntryFile`): its folder (the bundled rules, a package, or the campaign), its file
  there, its id and, for a heading's result, the heading; never its name. A ghost with the Library icon and
  its name follows the pointer. A note editor takes any entry on the path of a dropped image (the note's
  ring and an insertion caret while it is held, the note under the release takes it). The drop finds that file again
  (`ContentIndex::at_entry_file`) and writes its link by the one link writer (`written_link`, which Copy
  link uses too) at the release point. Keep the selected words intact. It is one step that Ctrl+Z takes back,
  and the note takes the keyboard. When no link can go there, a small warning under the note says why, with
  Dismiss: another folder's file has the id, the entry is not in Lookup, the heading is gone, or no link can
  name that file alone. An encounter or group editor's roster takes a creature that the Add list of that
  roster offers, and adds it by that Add; the page hands the roster on screen (`Roster`) to its Add, its
  Enter, the drop's mark and the drop (`Encounters::drop_adds`, `add_dropped`). Any other entry, another
  file or folder of the id, a heading, a party member on a group, or a party member or NPC already in the
  roster shows no mark and does not land. On release the editor footer says why in the warning tone.
  The next drop, an Add, a change of target, Save or a new campaign read clears the warning. It also
  ends as soon as the entry could join, for example after Undo. Escape leaves no new message.
  The key paths for the same acts are the link picker (`[[`) and the Add search.
- An image viewer shows an image in a modal over a rail-coloured backdrop, with Close (Esc) and its name.
  Fit (0) shows the whole image at up to its original size. Use 100% (1) to read small details,
  the wheel or + and − to zoom between Fit and 800%. Disable steps at each limit. A blocked
  step keeps Fit active across a resize. Offer drag and arrow keys only when the picture overflows.
  Close or Escape returns the keyboard to the picture. The viewer reads the dimensions
  before the image loads.

- Find (`kit::find`, Ctrl+F) acts where the keyboard is. A text view draws its `FindBar`
  above the scroll area. Each session editor puts it at the foot of its own pane.
  Give the documents in a view the same `FindHandle` (`Markdown::find`, `NoteEditor::find`,
  `EntryView::find`). Use `Pane::find_in_header` to reuse an
  existing row and keep the text still. Find takes the Library toolbar or the Lookup search row.
  Closing it restores the controls and the search words. In a reader pane narrower than
  `PANEL_MIN_WIDTH`, give the field its own line above the controls. With room, use one row
  for the `Find` field, the count (`3 of 12`, `No matches`) in muted `Small`, then `Find options`,
  `Previous match` (Shift+Enter), `Next match` (Enter) and `Close find` (Escape). The default
  ignores case and includes partial words. **Find options** offers **Match case** and
  **Whole word**. The latter excludes a match with a letter or digit immediately before
  or after it in the displayed text. Mark the button while either option is on.
  Changing an option recounts matches for Find and Replace. Closing resets both options.
  In a note, **Edit match** (Ctrl+Enter) closes Find and places the caret at the start
  of the highlighted text in its own paragraph or cell. Disable this for a read-only
  preview or a match without a known text position. A find searches the
  words the document shows (`markdown::found`). Each drawn block maps its words back to the Markdown.
  The active block uses the same map as its text input. Find can cross a hidden mark and skips hidden
  comments and destinations. In Source, Find searches Markdown throughout this editor. Field rows are searched in the
  words they show (`markdown::field_row`: `hit points`, `Yes`), and what the layout adds with no source
  (the blanks after a short link, a link's icon) is left out of the words searched. Each match keeps where it is
  drawn (`found::Match`: a paragraph's shown words, a table's cell, a block drawn whole) and a source byte
  for its reveal; the current match is kept by what it is, so matches found again before it (an opened
  block, an edit) do not move it. Matches are tinted
  behind their words (`found`), the current one stronger (`found_current`), only on the rows built; the
  current one comes into the column's view a third of the way down. Reveal the matching table
  cell horizontally once, then leave the strip free to scroll. Escape closes the bar and gives the
  keyboard back where it was at the last Ctrl+F from outside the bar; the bar keeps its words for the next
  open. With the keyboard on no text,
  Ctrl+F opens the bar of the text the DM last pressed in (while no control holds the keyboard); else a kit
  search field (`TextField::search`) in the keyboard's part of the window (the page, or the side panel)
  takes the keyboard with its words selected; else the first text's bar opens. While a raised layer is drawn
  (a `Dialog`, a `kit::layer` menu, the full-size figure, the note editor's link picker), Ctrl+F chooses only from the
  targets in the top layer and does nothing under it: a new raised layer starts with `find::layer_start`.
- Every note editor has Find and Replace. In the editor, Ctrl+F or Ctrl+H uses a nonblank
  selection on one line of at most 512 bytes as the search text. Search the displayed words in
  Formatted and the Markdown in Source. Start at the selected occurrence, even when an earlier
  paragraph or preview contains the same words. Keep Find below the words
  of the focused session editor. Leave the other editor in place. Show **Replace** beside
  Find to open the replacement row. Keep Close at the right edge in the same place as the bar
  grows. The compared session has Find only.
- Find and replace (Ctrl+H, `find::FindReplace`, taken by `FindHandle::on_replace` on the host): the find bar
  opens, and while a document drawn can replace its words (`Markdown::replace`) a
  second row shows under it: the `Replace with` field, then `Replace` and `Replace all` (quiet buttons).
  Use the same **Find options** for marks, the count, Replace and Replace all.
  Limit the editor’s bar to LIST_MEASURE at the text edge.
  Tab goes from `Find` to `Replace with`. Shift+Tab goes straight back. Keep all buttons in the Tab order.
  In the left editor below `PANEL_MIN_WIDTH`, give each field its own line. Put the replacement
  buttons below the fields, then the count and navigation buttons.
  In `Replace with`, Enter replaces the current match and moves to the next one.
  Ctrl+Alt+Enter replaces every editable match. Find counts words in embedded notes.
  Replace skips them and reports the read-only count.
  One Undo restores the edits on both sides of a preview. If a replacement would break the
  label with a bracket or backslash, count it under formatting. Count protected link targets
  separately and direct the DM to Source. This includes links that use their label as the target.
  Protect destinations in Formatted even when a selection shows table markup.
  Source allows direct edits to a target. Resume after the inserted words. At the end,
  stop until the DM uses Next or Previous. Show how many matches remain and that Next starts
  over. When no matches remain, another press of Enter or Ctrl+Alt+Enter shows `No matches`.
  Deleting all the words of a styled span takes its surrounding marks too.
  A replacement that would split a cell leaves that cell alone. Report how many matches were skipped.
  A replace starts from `found::Match::source`, the source bytes that hold the match exactly as it is
  drawn, as the parser carried them (`source::Map`, a paragraph's words and each table cell's). A match that
  is not one exact run of the source (across a mark, beside a link's hidden target, a field or a title drawn
  in other words) has none, and is left. A replace is asked with the matches of one frame and carries the
  words they were drawn on (`Replaced`): when the words changed since (a second Enter before the next
  frame, a key typed), the whole request is refused before any edit and the bar says `Not replaced: the note
  changed`. Else the document checks each range is still a match and makes them one edit through its own
  edit path (`NoteModel::replace_matches`): one Undo step in the note. The count's place says what the
  replace did (`Replaced 3`, `Replaced 3; 1 left (formatting)`) until the DM's next move. A find bar is its
  note's. Keep a bar per campaign and session in each editor and reference view.
  On return, recount matches on the current words without running Replace. Switching to source keeps the bar.
  The bar's keys are two key tables in its key contexts (`find::KEYS`: Enter, Shift+Enter, Ctrl+Enter, Escape,
  Ctrl+Alt+Enter; `find::REPLACE_KEYS`: Enter in `Replace with`), and the Keys panel lists both as modes
  (`In the find bar`, `In Replace with`).

### Known gaps

The GPUI app does not yet meet these rules:

- Find skips related links and an embed’s `From` label. On the DM screen, only the
  Lookup tile has a find bar.
- A roll table, an inventory table or a table without a reliable source map opens whole in `Mono`.
- Up and Down follow rule V. On a soft wrap they can land one stop away from the position a plain
  text field would choose. They follow the visible columns and skip hidden spaces and marks.

### General rules

A whole empty page offers a first action. When several actions can start the page,
show the most useful one first and put the others in a menu. For an empty search,
name the missing kind and offer a next step that can change the result.

All form labels use sentence-case muted `Small`. Use `Group` for group headings and `Label` capitals for compact captions and columns. A
heading over one input is a field label. When `Group notes` or `Read-aloud and notes` starts a separate
column, its label becomes the section heading. Both use the same `NoteEditor` builder and end at the
column's right edge. Each draft keeps its own history. Save writes the encounter or group with its
notes. Until then, keep the notes in the local draft. An empty
section inside a list page has one muted line below its heading, with no zero count or full empty state.
Tabs and page headers omit zero counts. Roster and Members use an underlined tab with a muted,
nonzero count. Overflow tabs use a quiet caret menu without a button border; it names and underlines the
selected page when that page is inside. Fight and Packages menus put the caret after the word. When closing could lose a draft, give `Stay here` the keyboard first.

The window's close button and Ctrl+Q both save pending notes and [local drafts](#keeping-a-draft).
Close quietly when the work is safe. Ask only about work the DM could lose or an operation that
needs a decision, such as stopping a recording. During a package Apply, show `Closing after Apply`
with `Stay open`. Keep the window open on Packages if Apply fails or leaves a warning.
If a draft could not be kept, name what is at risk, even a new template's name or a scene waiting
for Add, or a new campaign name or folder. Say where `Keep editing` will open the first item
and how to stay here. In this prompt, Enter on `Stay here` and Escape both return the
keyboard to the previous control. Tab to `Keep editing` to open the named draft. Offer `Save and close`
only when each item has a Save that can run now. Use each item's own save checks. After a failed
retry, name the files saved. Show each common cause and next step once above the affected items.
Link each editor separately when several need attention. Name the participant and field for a fight draft.
Offer `Keep draft and close` when at least one direct write failed and each failed write has a
current local backup. Unsent sheets with verified local copies can stay alongside those backups.
Keep the separate sheet prompt when only sheets remain. Other decisions still block this choice.
Recheck the drafts and their file before closing.
The next launch restores the unsaved words and leaves the campaign files alone.
Reserve `Close and lose changes` for actual loss. Name each running operation that stops and
each sheet change that stays on this computer. Closing never presses Create or Add for the DM.

Keep unfinished session details, template names, scenes, characters, packages and entries
with their original campaign. Let the DM switch once those forms are saved locally.
Check the latest edits before leaving. A failed write, a pending file save or an active
operation that needs the campaign still blocks the switch.

An open menu or drop-down measures its rows from the words, fonts, width and scale. A closed one measures
no rows.

**Back and Forward.** Place two adjacent 28 px square arrows beside Splat in the rail.
Keep the background clear at rest. Give each arrow an accessible name. Hover and keyboard focus
show the destination, right-click and Shift+F10. Show the shortcut only where it acts.
Dim an unavailable arrow in place and explain why on hover and focus. Use this same rule
for icon buttons and button hints throughout the app.
Right-click an arrow or press Shift+F10 or the Menu key on it to see visits in that direction,
nearest first. Group adjacent visits under their page. Each row keeps the page name for
screen readers. For matching titles, show and read the folder, package, event number or
passage within the note. Let the menu extend past the rail.
Limit the menu to half the window height and scroll to older visits.
Escape closes the menu without moving.
A jump keeps skipped visits available in the other direction. A new visit clears Forward.

The arrows, Alt+Left and Alt+Right, and the mouse's Back and Forward buttons go back and forward
through the places the DM visited in this window. Keep the page and its open World note, session,
saved encounter or group, Library entry, Timeline event, Party inventory or character sheet.
Include the chosen Campaign, Settings or Encounters tab. Following a link to a passage
in the same World note or choosing a section or search excerpt adds a visit. Scrolling and
moving the caret do not. Count one Lookup search as one step while the DM types. A step that would replace unsaved work waits for the DM. For events and sheets count an
explicit open and skip arrow movement and previews. Every way to move counts (the rail, a link, a search result, `Open in …`, Start
fight), because the window records the place it shows once a frame, not the move. A step opens its place as
the rail and a link do: unsaved work stays, and its page says why it holds. A place whose item is gone (a
deleted note, a closed run) is skipped with no message. The history lasts for the session of the app.
Lookup keeps its own history. One rule decides which one a key steps: Lookup's while the keyboard is inside
Lookup (the side panel or the DM screen's Lookup tile), else the window's. The mouse's buttons step Lookup's
over Lookup, else the window's. At either end of Lookup's history, a side button stops there.
The arrows beside Splat always step the window.

World and Lookup keep separate reading positions for each campaign, note and
passage. Back restores the scroll position and the direction of the selection.
Each canvas card keeps its own caret too. Keep typing Undo and Redo for the last
32 edited World notes after their editors close. All readers of one note share
that history. Check the file again on return. A different file or changed bytes
end the old history. Closing the window clears these positions and histories.

### The save row

`design::save_row` (`DraftState`, `SaveWord`, `SaveWeight`) decides the state word, Save's weight, why
Save waits, Discard and the campaign-switch reason. The caller says what is true of the draft. `Ctrl+S`
follows `DraftState::can_save` through the root's save owner (`gui::pages::save_key`). The root's `Save`
binding is the only `Ctrl+S` binding. `design::results::STAGED` counts it.

Use `gui::pages::save::scope` on each form when several share a page. The form with the keyboard owns
the shortcut and its hint, even if Save must wait. Show the reason and leave every other form alone.
From navigation, only one visible pending form can take the key. If several are pending, focus one to save it.
A control in Notes or Lookup never saves a form on the page behind the panel.
Use `Button::key_when("Ctrl+S", owns)` when the shortcut follows focus. Hide the hint
when another control owns it and keep its space so the button stays in place.

The words of a save state are one set, wherever work saves (a Save, an autosave, a staged change): `Saved`,
`Saving…` (an autosave that has not written yet), `Unsaved`, `Not saved` (the disk refused the write) and
`Changed on disk` (the file changed under the work; also a saved run's label part).
`SaveWord` owns them (`words`, `status`); a view that shows a save state takes its word there, and its tone may
be its context's (a saved session note is muted). The design lint refuses those words, and the forms they
replaced (`Notes saved`), anywhere else (`phrase-owner`). A line on another page that names its work keeps its
subject (the rail's `Notes not saved`).

For Library Markdown and encounter, group and creature notes, pair `Unsaved` with
`Draft only`. Save checks the whole object before it writes. Keep room for both lines
when a result replaces the status. A switch takes effect at once. Use a checkbox
for a choice that takes effect when a draft is saved or a fight starts.

A save row keeps its state and quiet `Discard` at the left and `Save` at the right. A draft that Save's own check
refuses says `Invalid`, changed or not: validity comes before whether the text changed. An encounter draft is
the exception: it says `Invalid` only while it has changes, because a clean one has nothing for Save to refuse, and
its rows' warnings name the faults. Other clean rows say `No
changes`, unless Save is enabled to repair something the file holds: then the state names the write with the warning
icon (`Save replaces the unread choice on line 23 with these settings`; `DraftState::repairs`), with no Discard, and
`Ctrl+S` saves exactly when the button can. When Save waits for something outside the draft (an open run, a folder
Splat cannot read: `DraftState::waits`), or another commit takes its place (a folder move's choices:
`DraftState::commits_elsewhere`), Save is blocked with that reason and the word stays the draft's; the campaign
switch then says `Discard to switch campaign.`, or `Save or discard…` while the other commit can save. `No changes to save.` belongs only to blocked Save's tooltip and accessible description. An open form's draft (`DraftState::cancels`) says `Cancel` where `Discard` would stand while it has no changes, with a reason after it when something waits for the form to close (`Cancel to add a Log line.`); when something else waits for the draft too, its lock says so in the caller's sentence (`DraftState::holds`: `Save or discard to add a Log line or switch campaign.`). A form's reasons stand on the row when the widest fits there, else on a line under the row that keeps its room in every state, so the first edit moves nothing. A save row
gives Save primary emphasis when the draft has changes it can save and the last Save did not fail.
Otherwise Save is secondary. `design::save_row` decides this. An unsaved draft owns the primary over its own page's other actions: while an encounter
draft has changes, `Save encounter` is primary and `Resume` or `Start fight` is secondary until the draft is saved or
discarded.
A draft that Save refused does not own the primary until its fault is fixed. A repair that a note was opened for
stays through a failed Save, until a Save writes. `Apply draft` in World and `Save repaired note` in World and
Campaign follow this. When several Campaign repairs have changes,
only the one with the keyboard can have a primary Save. The others keep their drafts with a secondary Save. Unsaved,
Saved and errors keep that left slot. When one cause blocks several controls, state it once at the cause: the
save row, run strip or recording row. Other controls use its hover text and accessible description. The rail
never repeats the sentence.

Keep the campaign switcher two `Small` lines high. For repeated names, put the shortest folder
suffix that distinguishes each campaign before its name. Include parent folders when the last
folder names match. Keep the full label on hover and in the accessible name. Let the open menu extend over the page. Keep menu rows one
`Read` control high. Limit each choice to 55% of the window width and at most one and a half
reading measures. Show the full name and path beside the menu on hover or keyboard focus. Keep every row clear.
Check the open campaign. A lock shows the reason first and blocks campaign choices.
Follow the campaigns with a rule, `Close campaign` when one is open and `Add campaign`. With no campaigns,
show only `Add campaign`.

A failed switch keeps the current campaign. Mark the campaign still open in the switcher.
Show `Switch failed` below it. Name the destination and the current campaign in the reason on focus and hover. It opens Campaigns and account in Settings. Clear the failure when
campaign settings are saved or reloaded.

Package, encounter, group, repair, recovered World fields and run-settings drafts keep their campaign-switch
reason after Unsaved and Discard in the save row. While Save is blocked, Discard is the one way out, so the reason
says `Discard to switch campaign.`; while Save is open it says `Save or discard to switch campaign.` Reserve its height so the first edit moves no content. Run
settings keep their full save actions on a second line at the right edge, so neither action is cut short.

A quiet action that ends a line of text is 24 px high (`XL`), like a link. The Last time line
already has a `Read` control, so `Carry over` matches it.

Use `button::line` when the gutter can hold a quiet action's `S` padding. In Lookup, which
also appears in a tile without a gutter, use `button::flush_line`.
A back link at the start of a line is the back link of
[Buttons and actions](#buttons-and-actions), never a quiet action with a back icon. Outside a message, such an
action has no icon (Lookup's `Show N results`, `New NPC`, `New location` and
`Copy the marker`), so its whole target clears every splitter without a wider gutter. Inside a message
(an Undo or a typed message's choice), an action with an icon that starts a line
hangs its icon into the message's own icon column, so its words start at the message's words. An Undo on its
own line below its message keeps its target inside the message's column: it never starts left of the
message's bar, so in Lookup, whose reader starts at its scroll area's edge, no part of it is cut. A
choice without an icon on its own line below a result message (`Use the copy in
encounters` below a package's registration message, and `Build an encounter` below a copied campaign's) has
the secondary border, as the same choice beside a plain result has. It sits below the result and its Undo,
and its border starts at the message's words. On a result, only Undo is quiet. In a
wrapping row the kit aligns whichever action starts each line. Lookup's
`Show all N`, `Show N results`, `New NPC`, `New location` and `Generate NPC`, Arrivals' `Show all`, and
World's type choices, `Make <type>`, Part of's actions (`Remove <group>`, `Cancel`) and message choices
(`Copy text`, `Cancel`) start at the text edge above them. UI text that names a thing uses curly quotation marks
(`Processing “Nightfall” failed.`), and an apostrophe in UI text is curly too
(`campaign’s`); file content, such as YAML, shell lines and a prompt for a model, keeps straight marks. The design
lint (`src/design/lint.rs`) fails on a straight apostrophe inside a word in a UI string.
A file line that follows a warning (the path, `Edit in Obsidian` and `Show file`) is that warning's action. In a
footer it is typed: `FaultMessage::new(&fault).file(FileLine::new(root, relative).edit().show())` (or
`Notice::file`). The part draws the path and the links from the warning's words, on one line when they fit, else
the path on its own line and the links under it, wrapped between whole links. The path is data: drawn as it is on
disk, never given a capital; a path wider than its line is cut in the middle (`Sessions/Ses…/Timeline.md`, a third
from its start), with the whole path in its hover and as its accessible name. Each link is a target of at least
`XL`, named with the relative path (`Show file: Sessions/Timeline.md`), shows the whole path in its tip on hover
and on keyboard focus, and opens the file (no press of the pane; `file:` URLs by the platform's rules). The root
must be absolute and the relative path plain (no root, no `..`), else the line shows the path and no link. When the file
is gone, both links block the launch. A warning at the bottom of the window says `This file is no longer there.`
and names the path. Each press checks again. The warning clears when the file returns, the DM closes the
warning or another file link fails. A file that returns opens only on a new press. The file line
stays in the footer's region, which scrolls beyond its room (a third of the pane when pinned). When several warnings name one file, the file line
follows the last one. The warning names
the row and the line, never the file (`Ember Cultist · line 20: The change …`, `Line 9: “Day 5” is day 1 in order. …`; the cause starts with a capital, R36); the
file line holds the path once. The encounter editor, the run setup and Save's blocked reason build an unread roster
row's words with one function, in the first form. Encounters, Rules and runs, Campaign, Timeline and run setup follow this. In the run
setup, a file line that fits beside the last compact warning sits on its line after an `L` gap; otherwise it wraps
below, at the warning's words. A reader's
file line below its title is not a message action and keeps its place.
A pane that can hold such an action at its text edge keeps a gutter at least `L` wide, so the target never
reaches a column splitter. The World page's centre has an `L` left gutter for this.
Other message actions use a secondary border. An Undo is a quiet action with the undo icon on the message
line, or below only when it is wider than the room after the words, where its words start at the message's
text edge. Measure the inset, the words, one gap and the action as drawn. An Undo never stands alone: its result is a short message
that it follows (`Links now say “<name>”.` with `Undo link update`, after the offer `Change links from “<old>” to
“<new>”.` with `Update N links`, `The first heading now says <name>.` with
`Undo heading change`, `Encounters now use the copy.` with `Undo source change`, `The stat
block now says Hit Points 24.` with `Undo stat change`, and `<name> is registered as a new campaign. Its D&D
Beyond link is off.` with `Undo add campaign`). Another choice after the result, such as `Build an
encounter`, keeps the result and its Undo. A later action on that campaign can end it. `Undo add campaign` takes back
only that registration: settings changed since, such as a registered package, stay. On reload, a result whose Undo would rewrite files checks
those files. If one no longer holds what the action wrote, the result and its Undo go away. A result that also
offers another action stays, and its Undo is blocked with the reason. The change still happened, so the
result's words keep the text colour: only Undo greys, on the message line, and the reason follows in `Small`
muted words at the message words. An Undo that waits for an open draft keeps its
words in the text colour too; the draft's reason is the save row's. Discard recovery is an Undo message too: info icon, bar,
`Body` text that names the draft, and quiet `Undo discard of <name>`, which names the draft in its visible words wherever they fit and always in its accessible name. An inline creation form has a `Label` title; its order
is in [Inline creation](#inline-creation).

Several safe choices after a message share one line when they fit. Put a destructive choice at the end
after an `L` gap, or on its own line below after an `M` gap. A message may hold one primary choice
(`MessageChoice::Primary`, filled), the act the DM most likely takes next, where nothing else on the screen is
primary: a recording alert's `Record again` or `Choose an input`, the record line's `Start recording`, an empty
Notes panel's `New session…`. It stands among the safe choices in their order; the place gives the primary to one
message, and the others say the same act bordered.

While a text search runs, Library and both Lookup views show `Searching…` with the busy icon.
Library keeps early name and fact matches available. Wait for the text results before showing
a result count, suggesting a spelling change or offering to widen an empty search.
Back remembers an entry opened from an early result. It keeps the previous entry with its
own search while that entry has no row in the new results.

In Library, give the results list the height below its controls. Let the rows widen so the DM can
read longer names and paths. The default column stops at 420 px to keep the open entry near the
results and give its tables the remaining width. The DM can move the splitter. Show the sections
column when the page has 900 px. Keep it beside Lookup while the page still has 700 px. At
1200 × 800 give Lookup its minimum width for this comparison. On narrower pages the section
and scope pickers replace the column. Keep any saved column widths for when they fit again.

Library, Lookup and encounter search rank equal names in this order: campaign entries, book and package
entries, then character sheet copies. The creature searches (Lookup, Library's entry search, World's creature
pickers, the encounter editor, the group editor, their `Choose for this campaign` buttons for unused packages, the replacement picker and
Arrivals) rank a creature's name in one order, which one function owns
(`matching::Typed::creature`; Arrivals' `matching::creature_tier` is its first three tiers): the exact name, then
names that start with the search, then names that hold it anywhere, in the list's order (`wolf`: Wolf, then Werewolf
before Winter Wolf), then the typed words in any order, then a typo. A short list ranks every match before it takes
its first five, so the exact name is never left out. In the mixed results of Lookup and Library other kinds keep their
word tiers (a whole word before a word that only holds the search). After the name tiers come the matches by other
words (section in Lookup, path, section or facts in Library). Both pages then search entry text.
The literal phrase comes first, then whole words in any order, then word prefixes. A spelling correction
in a name comes after all matches as typed. A correction in the text comes last. Within a tier, results
sort by origin and then by name. Creature results keep names close to stats with an `S` gap between
results. The CR column fits `CR 1/8` plus an `M` gap. Paths shorten before file actions wrap; hover keeps the
full path.

### How settings apply

In Settings and on the Campaign page, a setting changes when the DM presses its form's Save or Ctrl+S.
Until then Splat keeps a [local draft](#keeping-a-draft). The rail names it and the save row shows
whether it is ready to save. `Discard` puts the saved settings back. A form's save row is the kit's
`SaveRow`, drawn from its one `DraftState`, so no form picks its own words, weight or Discard. The forms:
Packages (`Save selections`), Rules and runs (`Save run settings`), the session folder (`Save session folder`), the run,
encounter and group folders (`Save run folder`, `Save encounter folder` and `Save group folder` on Link and
folder, each writing only its own property), a campaign's
details (`Save details`) and Recording and processing (`Save settings`). Keep the save row and
privacy reminder visible under the tabs. `Save settings` includes pasted API keys. The account has Connect.
Keep API keys and sign-in cookies out of recovery files and Undo results.
A setting that cannot wait for a Save says so beside it, in the words of `kit::APPLIES_AT_ONCE`: Touchpad's
scrolling speed (the DM feels it while scrolling) and the D&D Beyond campaign link (an act on the campaign with its
own result and Undo). A form whose setting saves elsewhere is not a fourth way: it is a bug.

Declare each `SettingsForm` in display order in [the registry](../src/unsaved/settings.rs).
The form gives its save row's ids, its rail words, its page and tab, whether it holds changes and its line
for the close prompt if recovery fails. Only a `SettingsForm` can have a `SaveRow`.
The rail and close prompt read the same registration. Keep editing opens the tab that holds the draft.
`Discard` of the Recording form keeps the non-secret fields in one result with Undo, until the form's next edit,
Save or Discard, or a read of its file. Its view reads only the draft. Recording and processing use the saved settings
(`in_use`).

The Recording form's file (`session-processing.json`) changes outside Splat too. Save writes only over the bytes
Splat read, and keeps the fields Splat does not know. When the file changed: fields changed on one side merge, and
Save writes them; a field the DM and the file both changed shows the file's words in the footer, with `Keep mine` and
`Use the file’s words`, and Save waits for the choice. A file that does not parse stays, named, and Save waits until
it reads again or the DM chooses `Replace it with these settings`. A gone file is named, and Save waits for
`Make it again`. If the file cannot be written, Save leaves all keys unchanged. A pasted key waits in its
field for another try. If a merge changes the service, retire its field before retrying.

For conflicting instructions, `Compare changes` aligns the two versions in one scrolling view.
Open at the first difference. Give each side up to one reading width. Put `Keep mine` and
`Use the file’s words` in the dialog. `Select text` opens the full read-only fields for copying.
Tab moves between them. Escape and `Close` return to the form without choosing a version.

## Keeping a draft

Protect what the DM would have to recreate. A single scene or a carefully rolled NPC can take more work
than a form with many fields.

- **Writing.** Save after 2 seconds without an edit or within 10 seconds of the first unsaved edit,
  whichever comes first. Typing again never resets the 10 seconds. Session notes, campaign
  templates, editable World text and Timeline events save to their files. The session plan and Timeline
  use the same timer for event edits.
- **Work waiting for a decision.** Keep a draft on this computer, outside the campaign, even if the input
  is incomplete or invalid. This includes instructions, source and repairs, a participant's DM note,
  a Log line, generated NPCs and deliberate choices such as declined package moves and the order of Quick
  actions. Keep the DM's words within the same deadlines. Save, Add, Create and Apply remain the DM's
  actions. A search, a dice expression or an initiative correction can stay temporary. So can a short
  value that the DM can enter again in a moment (a journey's length).
- **Feedback.** Distinguish saving, a draft kept on this computer, a change saved to its file and a failed
  write. Use quiet status text for progress and success. Keep the last confirmed status during a
  quick write. Show `Saving draft` if a write still runs at the next one-second poll.
  If a note reaches disk but the system cannot confirm the folder change, a warning and a retry are
  allowed but not needed: it takes a disk fault. Timeline shows none. Keep a warning beside any later
  save error until a write or reload succeeds.
  `Draft saved locally` in the rail means a copy is safe on this computer. Name Session or World
  when that note editor owns the only draft. For a single settings draft, put that confirmation
  in its link’s hint. Otherwise open a list from the receipt. Name the object and the editor,
  including the host note of an NPC and the subject of a thread. Count the drafts within a group.
  **Unfinished answers** opens Questions at the selected draft. Keep the local list available
  from the write error and the locked campaign switcher. When an editor is unavailable,
  **Review** shows the saved words. Close or Escape keeps them. Offer Copy and Discard with
  Undo. Keep **Discarded drafts** reachable even after the last draft goes.
  Keep all fields of a form
  together until Save writes them to the
  file. Its row can still say `Unsaved` or `Invalid`. Only a successful file save earns `Saved`. In the rail, `Draft not read` and `Draft not saved` open
  a panel over the page at reading width. Name the campaign or the settings the draft protects.
  Show the file path with the filename visible at the end. Give the full path and system error
  on hover. `Copy path` copies the full file path and briefly says `Copied` on that row.
  For a read error, advise keeping a copy and checking the file. Keep that advice through a
  later write failure and after the new edit ends, until the damaged file is read or repaired.
  For a write error, advise keeping Splat open and saving or copying the work while Splat retries.
  If both errors occur, protect the open work first. Keep both paths available and wait for a
  successful write before suggesting a restart. Retry window settings separately. Show a quiet
  warning if the retry fails.
- **Returning to work.** Link each blocking form in the rail. Include edits to a session’s title,
  number or date, and template, scene, character, package and entry drafts.
  Link failed Session notes and templates separately. Use the same destination as `Keep editing`.
  A locked switcher lists the forms and files that need attention with links to resume each one.
- **Restart.** Restore the draft to its own campaign and object when available. If the file changed,
  keep both versions. Recovery never publishes source, appends a line, runs a command or sends a sheet
  change. After a successful submission or discard, end only that draft. An unrelated draft stays.

`Copy my draft` copies the full draft, even when a Library file is missing or unreadable.
To keep one change, copy it from the desired side of the comparison. Reload and paste it
where it belongs. Copying a change leaves out the blank spaces for missing lines.
Draft comparisons align unchanged lines before drawing. Blank rows mark actual additions
and deletions. Highlights and line counts use these aligned rows. Adjacent changed rows form one group.
Show `Change 1 of 3` between Previous and Next. Both wrap and move by group, even under
a repeated heading. Hide the navigation for one group. The copy buttons use the same groups.
Encounter and group conflict comparisons use disk layout and include outside properties and prose that
Overwrite keeps.

`Discard` takes one press, with no dialog. Show it only for a dirty draft, apart from Save. Keep `Draft
discarded` and `Undo discard` until the next edit. A later disk change also clears Undo discard. Library shows the
discard message and Undo in the save row. For a parse error, shorten the result to `Discarded`,
leave the full message on hover and omit the shortcut labels to make room for the correction.
Keep the editor still as the draft changes. Keeping a draft in the close dialog restores
its editor focus and cursor.

A changed file stops saving. Name the thing in the message. “Bridge Ambush changed on disk. Your draft is safe until you choose.” For an unnamed note in World repair, use “This note changed on disk.”
Start at the message text. Give Session, World, Library, Encounters and Timeline the same order.
Use `Copy my draft`, `Use disk version` and `Overwrite with my draft`. Explain when reload has
Undo. Ask before an irreversible choice and put Cancel first. Reserve red for the final confirmation.
On a missing encounter, group or encounter creature, offer removal with Undo.
The result says `<name> removed. Its draft was discarded.` and offers `Undo remove`.
Library offers `Try again` for an unreadable file, `Save my draft again` for a missing one,
and names the new path for a moved file. Its note about entries that need a deleted file sits in the same
column, above the choices. World Overwrite saves valid text; invalid text returns to the repair
editor without a write. World Reload keeps the replaced draft for one `Undo reload` on its message line until
the next edit. If the note changes again on disk before that edit, the held draft comes back as unsaved work and
the choices show again: Overwrite writes only the DM's own changes over the newest file, with Undo, and Reload
holds the draft again for `Undo reload`. A deleted note does not bring the held draft back. A run offers `Save as a new file`, then an `L` gap (16 px in all) and red `Replace the file with this fight`, a typed message's choices (`MessageChoice::Lose` for the red one): both start at the message text.
For encounters, groups and creatures keep any warning about a duplicate identity above the actions.
Below the choices, as World's lines do, one `Small` line for each part that differs says it in the DM's words, with a
muted label: `Name: your draft says “…”; the file says “…”.`, `Notes: your draft adds “Ash on the water.”; the file adds
“Written outside Splat.”`, and for a table by its heading, `Roster: the file names the same 8 rows in another form.` A
row that holds an id is the same row whatever form its link takes. The comparison stays below.

In prose comparisons, give each side up to `READER_MEASURE` for text. Keep matching lines
close together on a wide screen. A source comparison uses the available width.

Name the session note or template in its own warning. Keep separate comparisons for the two drafts. Keep Record available because audio uses its own file.
Keep the notebook panel and its selector in place. Pause the plan. On Session and in the
Notes panel, keep the warning and its choices in the bottom banner through **Compare changes**.
Keep the toggle still. Align the note’s warning and choices with the Notes panel, extending
left when they need more room. In a conflict, limit the Session draft and comparison to
two `LIST_MEASURE` widths and their gutter, even before Compare opens.
Show the draft and disk text side by side in the note’s prose face.
Use a spare column beside the editor when it holds at least `READER_MEASURE`.
Otherwise give the comparison up to half the editor’s space. In the Notes panel
keep the editor above the comparison so its first line stays in place.
Typing leaves the comparison in place and marks it **Out of date**. **Refresh comparison**
takes a fresh copy of the local draft. **Hide comparison** gives the room back to the editor.
Wait for a choice before writing the file or opening another session.
Show `Copy my draft` before Overwrite and Reload. Copy the whole draft's Markdown only if the
revision still matches. Leave both versions intact and show **Copied** in the button for two seconds
for that revision. If the comparison is out of view, keep the warning and choices in the bottom banner.
Overwrite replaces only the template body. Properties removed outside Splat stay removed on later saves.
If the first lines of a template or World note would read as properties, Splat puts an empty
property block before them so they stay in the body.
For a session note or template, show `Replaced the file with your draft.` and
`Undo overwrite <name>` in the footer. The offer belongs to that file across visits.
An edit to the draft or a change to the file ends it. Check the file again on Undo.
Restore the previous file byte for byte and keep the DM's words as the local draft.
For session notes, templates and World text, `Undo reload` restores the draft against its original file.
When that draft still conflicts with the file, show both versions again and keep autosave paused.

Library uses its editor's monospace face and line height. The editable source, its save row and a
side-by-side draft and disk comparison take the full pane width. Built-in source and the lone draft
of a deleted file keep a 720 px measure. Text wraps
at word boundaries. Selected fill and a line mark show differences. Open at the first difference with two
whole context lines above it. Show `N lines differ` and the nearest heading beside that count, such as `Under
the heading “Recovery”`; let the sentence wrap. Missing rows stay blank with a muted hatch and the accessible name `No
line`.

## The Reader

### Reader parts

The Reader parts (`src/gui/kit/markdown/`, `src/gui/pages/reader/`) give every page its Markdown and entry
views. Pressed links, rolls and roll tables go through the app's state context (`StateContext`, which
`kit::markdown::Host` holds, installed by `pages::reader::init`), and the frame logic routes them (`Splat::route`,
`poll_background`). So a page calls the same state methods after a reader (`markdown_view::take_lookup_link`,
`rolls::take_ask`, …) and needs no handler for them.

When a Markdown link contains only a creature ID, show the creature’s name if exactly one file
supplies that ID. Keep explicit aliases. Leave missing or ambiguous IDs as written. This applies
in every reader, including encounter rosters and group members in pinned entries.

**Markdown** (`kit::Markdown`) draws headings, paragraphs, emphasis, code, block quotes, callouts, rules, lists (each
mark in its own column, nested levels, #949), task boxes, tables, roll tables (`<!-- splat:rolls … -->`, or
a table with no marker whose first column reads as a die's ranges, `roll_table::implied_marker`: **Roll** and a
typed roll under the table, the rolled row marked; under the Roll row, one `Read` control high, the result
with `Copy`, and `Add to Log` where the host gives `on_table`. The result is its table's: it ends at the
table's next roll or a change of that table (its words, marker or rows), and stays through any other change of
the note (typing elsewhere, a Log line, a save); a table with no marker also offers `Add to roll
tables`, which writes its marker through `roll_table::mark_table`, and the host's guarded note write), inventory and `Field`/`Value` tables,
figures (local art in place; an embedded image is found as Obsidian finds it, `world::Images::find`, and one
that shows nothing says why in its place: `(Image not found: x.png)`, two images of the name, or, for an
image in the vault's attachment folder outside the campaign, `(Image outside the campaign: x.png. Move it
into the campaign folder to show it here.)`; a press, or Enter with the keyboard on it, opens one full size over a
rail-coloured backdrop, at its own size or shrunk to fit, with zoom, pan and `Close` (`Esc`)) and links.

A callout (`> [!kind] Title`, parsed by `note_editor::callout`) has a quote bar and a title line.
Show the kind in muted words, then the title in strong prose (`Warning · Bridge out`). Omit the
separator if there is no title. In readers and formatted notes, put a fold control before a
foldable title. `[!kind]-` starts closed with a right arrow and only the title in view.
`[!kind]+` starts open with a down arrow. Click the arrow or Tab to it and press Enter or Space.
In source, show the full callout with its marker.

Each reader keeps its own callout folds (`controls::Controls`). A fold ends when the marker changes
or goes away, the reader shows other words or the reader closes. Lay out the rows below again.
When Find matches hidden words, open the callout and count its matches. Close it when the bar
closes or the DM presses the control.

In World, Lookup or an entry reader, a paragraph that contains only `![[Note]]` or
`![[Note#Heading]]` outside lists and quotes shows a read-only preview (`kit::markdown::embedded`).
Show the words below `From` and a link to the note (`kit::Link::object`, with its card).
For a section, label the link `Note · Heading`. The note keeps its own name for rolls.
Mark the preview `Read only`. Inset its header and text by `S` from a hairline in `rule` that
ends with the last line of the preview. Use the same boundary for a session recap.
Use `lookup::embed` to resolve the note and heading. These readers use the words in the index
and refresh when it changes. Warn when the note or heading is missing, the name is ambiguous,
or the note already appears around the preview. Expand up to three levels (`embed::DEPTH`).
Deeper embeds stay links. The index keeps the original Markdown.

Find Obsidian comments (`%% … %%`) once for the whole note with `note_editor::comments`.
A comment can span blocks and an unclosed one runs to the end. Omit its words from readers,
callout titles, session previews and plan lines for Carry over. In written spacing keep the
lines and use one muted mark, as for an HTML comment. An active formatted paragraph hides
inline comments. Use source to edit them.

A note link (`[[Name]]`) opens Lookup. If the campaign is still loading, open the exact
match when it is ready. If there is no match, show suggestions. Keep the keyboard in the
editor. A new search or closing Lookup cancels the request. Timeline links open immediately.
Keep the source file for heading links and for relative paths while the campaign loads.
Resolve relative Markdown links such as
`[door](../Places/Gate%20House.md#Door)` from the folder that holds the link.
A path starting with `./` or `../` names only that location. A path outside the campaign
is missing. For any other path with no match there, try the campaign root and then the name.
A block link (`[[Note#^id]]`) opens the note at the block. A block id (` ^id`) must end a
paragraph or list item, in plain text after the last link, code or mark. A reader hides it
and accepts it as a jump target like a heading.
A bold name that resolves to one entry goes to Lookup. A missing link shows a warning.
In an editable note, click its words or press Ctrl+Enter in the link for **Choose existing**
and **Create**. Escape keeps the original link. Keep its label and heading or block target.
Show the proposed file path before creation. Resolve `./` and `../` from the source folder.
Reject a path outside the campaign, hidden files and empty file names. A read-only warning
has no action. A web link opens the browser. A dice link asks for its roll (Shift for
advantage, Ctrl for disadvantage).

In the note editor and in a plain note in World, Lookup or a DM screen tile, put an arrow
on the right of a heading with content. Click it or Tab to it and press Enter or Space. A fold
keeps its heading and hides everything down to the next heading of the same or a higher level.
Opening a parent leaves any folded child closed. Tab and Copy skip hidden words. Find still searches
them and opens the sections that contain matches, including matches inside embedded notes. A jump
to a hidden heading or excerpt opens the sections above it.

Each editor keeps its own heading folds for the open note. A section can include an embed, a warning or
the plan count. Each preview keeps the source range it replaces. A hidden title cannot
fold away the whole note. Each read-only view keeps its own folds until it closes or the indexed
note changes. Folding never writes the file. When the first block is a foldable callout, Tab
offers a line before it so the next Tab can reach the arrow. Only typing adds the line to the file.

Drag across Reader text to select it. Ctrl+C copies the selected words in reading order. A table or
field row uses a tab between cells and a line break between rows. Copy includes the words of links
and skips hidden markup and the padding around small links. The selection belongs to one entry in
one reader. An embedded note has its own reader. A resize or scroll keeps the same characters
selected. Another press, a change of entry or words, or a layer such as the picture viewer clears
the selection. Text fields and the note editor keep their own selection and copy commands.

A reader link, number, tile or figure acts on a click (down and up on it), or on Enter or Space with
the keyboard on it. A press that moves more than 3 px on either axis is a drag, even if it returns
to the same spot. A drag never opens a link or picture, arms an attack or rolls dice. Shift+click
and Ctrl+click still choose advantage and disadvantage.

A Markdown view's links and figures are Tab stops only where the view knows its scroll column (`jump_in`):
there each comes into the column's view as it takes the keyboard. Without one they are pressed with the
mouse only (a focus the DM cannot see is worse than none).
Each link has its own target over its words. The paragraph's words element places it from its own layout
(`kit::markdown::words`), so no frame draws a link without its target: while the paragraph keeps the size its
link boxes were measured at, the targets are built from the kept boxes and laid out with the words in the
window's one layout pass; only a frame that measures them (after new words, a new index or art, or a resize)
lays them out as a layout root of their own. A press held on a
link acts at its release while the words stay the same: a new link index or new art between the press and
the release (a saved note, a sync) does not end it, and the link goes where the index at the release says.
A held press names its link, figure, task box or Roll button by the source byte it starts at (`parse::Control`;
two controls never share one), not by its count among the others. The release is a mouse up on the control
under the pointer, which keeps nothing from the press under an element id: it acts when that control and the
words are the held ones, even when a new index or new art adds or takes away other controls; else nothing acts.
What a control keeps (its element ids, its keyboard focus, a roll table's typed roll, result and pending roll)
follows the control, never a count: one function (`controls::Controls::carry`) carries it through each new
preparation. A control is the same one only when both hold: its place is certain (the change did not touch
its own words, no equal text around the change could put the change on its other side, and no other old
control comes to the same place; a table's own words end at its last row, without the line break after it),
and it acts on the same thing (a link's resolved target, a figure's file, a
task box's line without its mark, a roll table's marker and rows). A task box's own words are its `[`, so its
own tick keeps its keyboard. Any other control starts again with nothing: no control keeps the keyboard, and
its result and pending roll go. A new index or new art keeps the words, so a control keeps its state while
it acts on the same thing. A roll table's kept state is keyed by its place and its act, so a table that a
sync replaced while its note was closed finds none of the old one's state. Every element id of the view
comes from one maker (`part_id`), from the control's identity and, for a link, its wrapped line.
Short links get `XL` of width. Long words break between graphemes. Parsed blocks and table columns are kept
under the element id, and made again only when the words, mode, document, link index, art or width change.
The words are compared by their string first: a caller that keeps its words in one `SharedString` (the note
editor, an entry's text) costs a quiet frame no pass over them. A `SharedString` holds words of 23 bytes or
fewer in itself, so each copy of them has its own address: those are compared byte for byte, at a fixed cost. The document draws by rows: a row is the blocks of one segment of
the note (`note_editor::segments`: a paragraph, a heading, one list item, a table, a code block, a blank run),
made with the blocks, and each row draws its own piece of the bars of the quotes that hold it. The document
places its rows itself (`kit::markdown::placed`): it keeps each row's height, and builds, lays out and paints
only the rows near what is visible of it (the part the content mask shows, and one view height above and below
it), the open block's rows in the note editor, the row whose control has the keyboard, the row of the figure
the viewer shows, and the rows whose Tab stops the keyboard can reach next. A host passes nothing for this. A
row whose height is not known yet (a load, an edit, a new width) is laid out in the document's flow, so the
document is as tall as its rows in every frame. A link or figure in a row that is not built has no target that
frame; Tab still reaches it (the rows that hold the next and previous Tab stop are built), but two Tab presses in
one frame can pass over stops between two far rows. What a row keeps for the DM lives in the document's kept
state (a typed roll, the open figure); a wide table's sideways scroll is the row's own, and goes back to its
start when the row has been out of the built rows. The cost of a frame is bounded for one document. A note's or
an entry's plain sections that follow one another are one document (`.sections(look, at_top)`): each `##`
heading is a block of it, drawn as the reader's section heading (`SectionLook::Note` or `Entry`), so the
sections have one placement and one Tab order, and a note of many sections builds only the rows near the view.
A typed jump to a heading belongs to the pane whose navigation asked for it (`kit::markdown::PaneJump`, one for
World's reader, Lookup's and the Library's). The pane holds what it showed when it asked (World and Lookup the
note's id; the Library a `Reading`: the entry's id and its file by owner and path, so a sync conflict's copy
with the same id is another reading). It gives its readers its `Landing` (`.lands(..)`), and only those readers
take its jump: a reader of the same note in another pane does not. The jump is one state (`jump::State`:
asked, waiting for the heights above the heading, landed, ended) moved by one function (`State::step`). It
lands on the first heading of that name in the part shown, even when the caret is in that heading. It waits while
a row above it has no known height. It ends when it has landed with every height above known, when the pane's
first complete frame finds no such heading, or when the DM scrolls the column: the DM's scroll always wins.
Each frame, before anything draws, World, Lookup and the Library say from their state what their reader shows
(`pages::end_heading_asks`); a jump for anything else ends, so another note, another view in the reader's place
(a found note, a session's text, a repair, a form), another page or a closed panel ends it. Another jump
replaces it. A jump for a note that no document paints lives until its pane ends it. A figure whose image is
still loading counts as complete: when the image comes, the heading moves down by the image's height.

| Call | Use |
| --- | --- |
| `Markdown::new(id, source)` | Reader prose at `READER_MEASURE`; `ProseCompact` below `READER_MEASURE - 60` |
| `.read_note()` | The previous session, embedded passages, World notes and encounter prep. Keep single line breaks in paragraphs and quotes. Use the Reader's gap between paragraphs. In book prose a single line break still reads as a space. |
| `.document(NoteFile::of(&entry))` | The file shown: its links resolve from it, and a followed note link says where it came from. A link to a heading of its own note (`[[#Ford]]`) stays in this file, also when a sync copy (another file) has its id: `ContentIndex::resolve_link` takes the file, never the id alone |
| `.compact()` | `ProseCompact` at any width |
| `.fields()` | `Stat` field rows; `Field`/`Value` tables become label/value rows |
| `.skills()` | A stat block's Skills row: each bonus's target covers its skill's name |
| `.row_words(muted)` | A plan row's words: `Body` on `XL` lines, no space after |
| `.full_width()` / `.wide_tables()` | Fill the parent / tables take the parent while prose keeps the measure |
| `.jump_in(&handle)` | The scroll column the document is in: its links and figures are Tab stops, and a typed jump scrolls it |
| `.lands(&landing)` | The pane's side of its typed jump (`PaneJump::landing`): only this pane's jump lands on the document's headings |
| `.sections(look, at_top)` | The words are plain `##` sections: each heading draws as a section heading (`SectionLook`) in the one document |
| `.on_note(f)` | A note link goes to the caller with the note's words; web links, bold names and dice keep the reader's routing (World's and the Library's readers) |
| `markdown::jump_here(landing, document, heading)` | A heading drawn outside a document (an entry's part with its own heading): put it before the heading when `Landing::wants` says the jump is for it |
| `.on_link(f)` / `.on_target(f)` | Replace the reader's routing (a note's `splat-note:…`, a URL, a bold name / any `LinkTarget`) |
| `.on_press_source(f)` | In Reader prose, a left press outside a control gives the caller the nearest character boundary in the source |
| `.hole(range, element)` | Replace the rows that start in the source range with an element at their left edge, as one row |
| `.written()` | Keep source line breaks and blank lines for the note editor |
| `.visual(Visual)` | In a formatted note, enable callout folds and show the host's previews for the current revision |
| `.on_task_press(f)` | A task box takes the press and, at the next draw, gives the caller what it does (`TaskAct`: the source byte of its opening bracket in the words shown then, and the state the DM saw), only while the box is the same item in the state it was painted in (`Controls::task`) |
| `.start(at)` | Draws the document from source byte `at` on; the parse, link definitions and every source byte stay the whole source's (the note editor's window). It works alone; a hole wholly above the start draws nothing |
| `.end(at)` | Draws only the blocks whose source starts before byte `at` (a section tile's window); an end at the source's end draws to the end. A hole wholly below the end draws nothing |
| `.source_probe(&probe)` | With `on_press_source`: fill a `SourceProbe` at each layout, so the source byte at a point and the drawn rows (`DrawnRow`) can be asked outside a mouse event (the note editor's Up and Down) |
| `.selection(Some(range))` | Shows the source range selected on the drawn rows, in `selection` behind the words: each drawn character whose source is in it (hidden markup has none, so an end inside it starts or stops the tint at the next drawn character); a one-space cell at the end of a drawn line whose line break is in it, and on a blank line, as the text area shows a selected line break; a list item's mark when it holds the line's start; a figure, a managed block, a rule and a table row whole when it holds any of their bytes (a table by whole rows, not cells). A quote's bar is never tinted. The hole shows its own selection. Only the rows built for the view are tinted (`source::tint`): a frame with no range does nothing more, one with a range costs the rows built. A limit: a table is one row of the document and is built whole, so a paint whose range touches a table of 2,000 rows visits 2,000 of them |

**Entry view** (`pages::reader::entry`) is the one reader of a content entry, for the Library, Lookup, the
run's side panel and campaign entries:

```rust
use crate::gui::pages::reader::entry::{self, EntryView, Source};
// Links: what related, feature and spell links open (`entry::index_links(index)` or `Rc::new(NoLinks)`).
// The text is made once per revision of the words (an index item's, a draft's parse, a run's step).
EntryView::new(id, (revision, revision), move || EntryText::new(&name, Some(&entry), &entry.body, source), links)
EntryView::of_item(id, index, at, links)  // an index's item, kept by its revision
    .empty_value_block(false)                // the value block above drew no row
    .run(RunValues { .. })                   // live vitals, printed values under them
    .related(element)                        // the related entries
    .on_open(|index: usize, window, cx| …)   // a followed related, feature or spell link
    .on_note(|note: &str, window, cx| …)     // a note link in its words (else it goes to Lookup)
    .jump_in(&scroll)                        // its scroll column: Tab stops
    .lands(pane_jump.landing());             // the pane's typed jumps to section headings
// `.render_with(&links, window, cx)` returns the view and whether a wide table needs the whole pane.
entry::title_with_art(title, subtitle, Some(&entry), cx)  // name, subtitle and picture
```

It draws line warnings, a reading's summary, a creature's stat block (identity, vitals, the ability table
whose modifiers and saves roll, detail rows, rules prose with actions as tiles and Spellcasting lists as
spell tiles), or the common layout (item summary, spell or encounter facts, source facts and prose, sections
under headings), class traits and features, related entries, then the closed end sections. Its parts are
public for pages that draw pieces of an entry: `entry::parts::{title, subtitle, heavy_rule, identity,
section_heading, detail, stat_detail, detail_row, help, source_prose, item}` and
`entry::tiles::tile_row` (action tiles from `rolls::plain::roll_tiles`). World's note reader is one view for
two hosts (`pages::world::reader::Host`: World's page and Lookup's compact panel), each with its own
`world::Reader`.

### Entry reader rules

The Library and Lookup share a rule entry’s title, art and kind line. Include the full SRD name
once. In Lookup, append the campaign or package to that line and keep the picture inside the
reader measure. Use the same `XL` line height for spell and creature facts. Wrap Senses between
the individual senses to keep the score with Passive Perception.
Find marks and reveals stat rows, facts and action tiles as whole controls. Keep the compact
fight card’s saves and details open at first. Show a linked creature’s CR, AC, HP and speed in
one wrapping line. In the end sections, say what the DM must apply by hand.

The entry view is the only entry reader. Library, Lookup, the run panel and campaign entries use it
(T6.4). A caller that draws a value block above the entry tells the reader when that block drew no row
(`empty_value_block`). The reader then leaves out its own gap before the prose, unless line warnings sit
above it. World uses this, so a typed note with no set values starts its prose where a plain note's does.
Lookup has no file line: there an empty value block draws nothing, and the prose keeps the reader's gap below
the kind line, as a spell's does, and so does a plain note's prose. Lookup's reader keeps the app's row spacing whether a search or a link
opened the entry. Library draws no value block. `design::reader` holds the typographic parts. Library uses the window's Back and Forward controls. A link, a list row, About and the issues menu
open a history entry. The first match the list shows while the DM types is a preview. Keep one
step for these previews until the DM selects, scrolls or edits an entry.

The Library toolbar fits one row. Start with `Read` and `Source` for every entry. Put the fight
action before `Pin…`. Give available actions priority when no campaign is open. Move actions
that do not fit into `More` at the right. At the narrowest widths, More also holds the two modes.
Always put Delete entry last in More, in red. Alt+Left and Alt+Right close More and follow the
window history. Changing file or entry id also closes More.

Explain a blocked action on the control itself. Give the reason on hover, on keyboard focus and
in the accessible description. In More, show it below the item. The save row names the state of
the draft. Under `Unsaved`, show `Draft only`. Explain that Splat keeps a local draft and
Save updates the file. Reserve that line before typing. After Discard, show its result and
Undo in that same row so typing keeps the editor in place. Keep the unsaved mark on its
list row only. Built-in Source explains how to make a copy to edit.

Lookup has its own Back and Forward. Both use Alt+Left for Back and Alt+Right for Forward. Lookup takes
the keys while the keyboard is inside it. The mouse’s side buttons follow the pointer.

Library omits `Library / <kind>` above the title. Its kind line does not repeat the package name: where two
packages share a name, it adds only the folder that tells them apart (`Creature · CR 1 · ashen-marches/`). Owner status
stays on one line in Read and Source. Shorten the path from the front, with the full path on
hover. On a narrow pane let the links wrap. Keep Show file and, for a vault, Edit in Obsidian.
During a draft, Back, a link or a list press opens the requested file in Lookup. Resolve it
by owner, path and ID. Explain if the file cannot be shown. An unreadable entry keeps `Cannot be read` on its owner line, in place of `Chosen for this campaign`, with the error
icon in the error tone; `Manifest deleted` has the warning icon and tone. The fault's kind gives both
(`Severity::status`), as for its row and its message: one fault, one tone.
A file that the system will not read at all (not UTF-8 text, or no permission) has no text to repair, in a package
or a campaign. Library keeps why the read failed, from the error's kind, as World does. Its row's cause is short
(`Not a text file`). Its reader keeps the title and a file line with only `Show file`: no Edit in
Obsidian, because no editor can open the file either. Below the title, an error names the file (`Splat cannot read
Notes/Broken.md as text.`), then the recovery in plain words, then quiet `Try again` at the message words.
Technical details holds the system's words. Source is blocked with its reason, and the reader offers no
`Fix in editor` or manifest replacement, until a read succeeds. Try again reads every file again. When an
open entry's file stops reading, a draft stays: the message names the file and says the draft is safe, with
`Copy my draft`, `Use disk version` (with Undo discard) and `Try again`, never a save over the file. With a draft
open, the reader's `Try again` reads the file at once and compares it with the draft, as any outside change. Splat never
changes that file. Until the DM chooses, the header counts that file and its owner line says `Cannot be read`,
as without a draft.
Below its title, show only the kind when known and the specific error with its file line.
Offer bordered `Fix in editor` below an unreadable entry's error, at the text edge.
It opens the editor at the error line. Show the correction beside Invalid on the save row,
with the complete reason on hover. A flagged value and a missing link also have a direct way
to reach their line. Returning to Edit after reading a preview keeps the selection and position.
Ctrl+F finds words in both the reader and the source editor. Keep front matter out of prose. Empty readers say `No entry open` or
`No note open`, then “Choose one from the list, or make a
new one.” Library omits the creation offer without a campaign or package destination.

Ordinary bold and bold italic keep the prose colour and emphasis. A bold phrase links to Lookup only when
it resolves to one entry. Explicit Markdown and wiki links stay interactive.
Reader links use accent text and an underline. Library links open in place; other readers open them in Lookup.
Each link in a paragraph is its own control: Tab reaches the links in reading order, a focus ring shows on that
link only, and Enter or Space follows it. Its accessible name is its words and where it goes (`the bell keeper
(opens Oskar)`). A missing link is a Tab stop when its editor offers repair. A short link reserves its target in the layout: a link whose
words are narrower than 24 px gets 24 px of layout width. Inside a line, its words sit in the middle of that
space, so the spare width is split before and after them and its target is centred on them. A link that starts
a line (at the start of the paragraph, after a line break, or where it wraps) keeps its words at the text edge,
with all the space after them. Punctuation that follows a short link (`,` `.` `;` `:` `!` `?`, closing brackets
and quotes) sits directly after its words, so `Deception +2, Religion +2` has no space before the comma. The
words stay where the text puts them, the spare width goes after the punctuation (the punctuation and a blank
after it count toward it), and the target grows right from the words. A short link that ends its line does the same.
A stat block's Skills row is the one exception: each bonus ends an entry with its skill's name (`Insight +8`), so
the row keeps the text's own layout, and the bonus's target extends left over its own entry (see stat blocks).
Prose keeps this rule, also after a no-break space. A link right after another short link gets as much space after it as before it,
so the pair reads evenly. The text after a link starts after its space, and the line wraps if it must. Two links
side by side have a blank between them, so each keeps its own underline. Where the body line is shorter than
24 px (compact prose and compact rows), every line of a paragraph that holds a link is 24 px, the first line
too. Each line keeps its words where an unlinked line has them and adds the extra height below them. So every
line has the same baseline offset, the baselines are 24 px apart, and the first line starts as an unlinked
paragraph's first line does. A paragraph without a link keeps its own line height. A link's underline
sits 2 px below its words' baseline and covers only its words, never at the bottom of a taller line. So every
link target is at least 24 × 24 px, stays on its own line, and never overlaps another link's target. Links 24 px
or wider keep their layout, and the paragraph's words do not change. The focus ring sits `XS / 2` outside the
link's words, so it never covers a letter, even at the start of a line, and it stays inside the reader's visible
area (World and Library keep an `L` gutter beside the text). Focus stays on the link when the layout around it changes, and another reader with the same words, or
a reader with a document beside one without (Lookup beside a Sessions note), does not take it.
Every reader resolves `[[Name]]`, `[[Name#Heading]]` and `[[Name|text]]` against World notes and entries the
campaign can use. Duplicate names open a chooser. Missing names keep their words, a dotted underline and `Not
found in this campaign` on hover. Broken campaign and package links also have a warning icon before the dotted
text and a list-row warning. The page header counts each file with a broken link once in its `N files need
fixing` (Library) or `N notes need fixing` (World) link, and its menu opens that file. Reference keys still work. There is one parse of
a note's words (`note_editor::parse`, with `[[links]]` read as links), and the Reader draws its blocks from
it: the note model's segments, the headings and the Markdown keys read the same parse, so they cannot
disagree with what is drawn. The Reader resolves each wiki link at its own link in that parse
(`ContentIndex::wiki_link`), never by a rewrite of the words, so the index cannot change a block: a `|`
inside a link in a table row is a table cell's bar, as Obsidian reads it (write `\|` there). A row's cells
past the head's, which the parse drops, get columns of their own (`note_editor::excess_cells`), so no
words are hidden: they show as written (a link cut by the bar is no link), without comments, and Find
reaches them. A roll table rolls from the head's columns only; a `Field`/`Value` or inventory table shows
only the columns it names. Read-only views in World and Lookup get the words with links the index wrote when it loaded
(`world::with_named_links`): it writes only the links that parse finds, and keeps a link whose `|` holds its
line apart from a table's head, so every view draws the blocks and cells the note editor draws. A link that
runs over a line break shows its source. While the campaign index loads, notes show each wiki
link's own label. Find and Replace use the same label in prose and table cells. A reader outside
a campaign shows the literal syntax. In
`[old](splat-note:Gone) and [[Lost]]` both links are marked missing (each wiki link is marked by its own
target). Hidden SRD provenance does not count as broken links; SRD page targets count as
found.

Readers hide reserved Splat data and any heading or rule whose filtered body is empty. Hidden source headings
and comments take no space. A stat block ends with its own gap: after it, the reader adds no lead gap, so a
creature with no source text to style (a converted or hand-written one) starts its first heading as far below the
closing rule as a styled creature does. Collapsed Source text, Automatic and manual rules, and File and source follow
the body in its scroll area, with one leading `M` gap. Automatic and manual rules tells the DM what Splat handles
and what to apply by hand. It also includes an item's fields and the data sections. File and source
holds only where the entry comes from. Unreadable files omit empty end sections. Related entries, Here
and Mentioned in stay above them at reader measure. In narrow creature readers, each vital keeps its label and
value together when wrapping. Pictures are 64 px thumbnails beside the title and meta line. Use one `L` gap
after the kind line, also before a warning or error that follows it, and one `M` gap after a spell's fact table. A standalone bold caption above a table is
plain text.

In Library, put a creature's stats on the left and its rules and actions on the right when
two `READER_MEASURE` columns and an `XL` gap fit. In less space, let the rules follow the stats.
Long entries without a stat block can use two or three columns at the same measure and gap.
Split at a section or paragraph. Keep a heading with its text and a table with its introduction.
Keep short passages, reference definitions and marked Splat data together. Use fewer columns
when a split would leave one nearly empty. Keep one scroll area and the same Tab order.
Span the end rule and reference sections across the columns. Put the scroll bar after the
last column. Give large tables the available width. Other readers keep a single column.

A stat block has a heavy rule, identity, labelled AC, HP and initiative, then a tight attribute table with
physical and mental abilities side by side and right-aligned numbers. Detail rows follow. A detail row's value
keeps at least `VALUE_LEAST` (160 px) beside its label; in a narrower column (an entry in a narrow DM screen
tile) the value goes under its label, as AC, HP and initiative stand (the row wraps: the layout decides, and
no caller passes a width). Each detail row's
label sits on the baseline of its value's first line, also when the value has dice links and a taller line
(`Skills`): the label reads where the value's words are painted. Every line of every detail row has the link
pitch (24 px), whether or not the row holds a link, so no row looks grouped with another; the extra height
goes below the words. A skill and its bonus wrap as one unit (`Sleight of Hand +5` never splits), and the
bonus keeps its own link target. The row keeps one normal blank between each name and its bonus and one after
each comma (`Insight +8, Perception +14`), whatever the bonus's width. A bonus's target is at least 24 × 24 px: it
extends left from the bonus over its own skill's name (the name and bonus are one entry), stays inside that entry,
and never meets another target. A bonus that must start a line keeps the short-link rule above. No card surrounds
it. Serif section headings sit over hairlines. Vitals come once from the schema-2 Stat block table. New
creatures store identity, CR, speed and ability scores there; printed source text stays separate. An absent
saving throw leaves an empty cell. Bad cells warn with their file line; valid values still lead in the reader
and run panel. Rejected vitals keep their original text and warning in the vitals area. Unknown rows remain
readable. Stat warnings name the field, bad value, line and repair. List rows and the file warning count
include flagged stat cells. The editor warns when prose AC or HP disagrees with the table, in the DM's words
(`Hit Points line says 24; stat block says 22. The fight uses 22.`), and offers `Use <value>` with Undo. In Edit
Markdown's two-line message space a warning that wraps scrolls there, with its action.

Spells and items show facts once, with no empty rows or machine lines. Spells use Casting Time,
Range, Components, Duration in book order; Concentration and Ritual appear in those values only when true.
Magic items use book case and put attunement in their identity line. Creature types use book case and keep
tags. CR supplies missing XP and PB; explicit mismatches warn by line, except lair values. Ability modifiers
and passive initiative follow their score or bonus. Printed creature headers stay in a folded
record quote outside the reading view. Run copy notices compare model and readable words, so a rewrite of the
same values alone does not report changed creatures. Copied creature fields use template book order, one flow line per stat.
Copies write schema-2 stat tables and keep prose. Creature templates use inline stat values and omit HP and AC
until the author sets them.

Imported rules reflow for reading without changing stored notes. `design::reader::run_in_title` bolds only a
named paragraph such as `Acid Breath (Recharge 5–6).` A title-case line above prose is a heading. Three or
more rows of numbers, or names and numbers, become a table. `presentation::reading_tests` checks every
built-in note. Sheet tabs use `Small` as a second level; later pages move into More so tabs stay on one line.

## The catalogue

Library is one catalogue of built-in, package and campaign entries. It opens on what this campaign can
use. Scope can show `All sources`, one package or `Campaign only`, without changing the active campaign.
Keep search and selection when scope changes. Editing, save state and `Copy to…` stay in this page;
package actions are inline. Do not use `module` in the interface. Manage packages uses `Heading` for its
pane title and `Label` for its sections.
Keep the catalogue aligned with the page title at every width. Wide tables and file comparisons
can extend past the reading columns without moving the entry list.

Anchor Filter at the start of the list. Put the result heading beside it when they fit.
With search text, show the match count only at `Search results`. With filters alone, use `Matches`.
Creature, spell and item lists each keep their own filters. All kinds and search show facts
in groups by kind. Start a search with only the current list’s filters. Keep changes to search
filters separate. Label the counts in the menu as totals for the selected sources. If the DM chooses
facts from two kinds, explain why the list is empty and offer to keep just one kind of filter. Escape
clears the search. The menu's choices are counted with each changed note and shared with the menu (`LibraryIndex::choices`);
a fact with more than 40 values builds only the rows in view.

Show a matching fact on the row. For a match in the text alone, start the second line with the kind,
then show a short excerpt. Show the folder on same-named campaign copies. Use Lookup's visible
words. Find the excerpt once per visible row per search. Keep the source when shown. A warning
or a folder that distinguishes two sources takes precedence over the excerpt. Hover shows the
full details, file path and excerpt.

A link, `Open in Library` or `Edit the copy` selects the entry's section, clears Search and
widens the scope if needed. Keep the filters. Name an entry outside the results above the
matches and leave it out of their count.
Back and Forward restore the file, scope, section, filters, kind under `Cannot be read`, search
and list position. Wait for text matches before restoring the top row. A new search, selection
or scroll takes precedence. Keep the last 32 reader positions by campaign, owner and path.
A link to a heading takes the reader to that heading.

The scope menu and the closed control both say `Available here` and `Campaign only`.
The search hint says `Search name or text…`. After Enter opens a search result, Ctrl+F opens Find
in that entry. Typing still edits the search. Keep the scope picker above the section list.
When space is tight beside Lookup, hide the section rows and put both pickers above Search.
Give them equal space and stack them if either would get less than 136 px.
Hide the entry list if it would crowd the source editor. A search stays in the selected kind.
Changing the kind keeps the words. Choose `All kinds` to search every kind.
About belongs to its package. Changing sources closes a clean About and keeps an edited manifest
with its package name. About reads its counts from the catalogue index.
A search without a match says `No entries match. Try fewer words.` Offer
`Search all sources` where more sources could help. Keep the words and filters.

The section list keeps a scroll lane clear of its labels. Counts describe the whole scope,
even during search. Keep the scope total in the accessible name of `All kinds` and leave it
off the visible row. For a group with one row, show its count only in the heading. Hide empty
categories and their headings.
Keep the closed scope control on one line. Cut long labels with an ellipsis. Preserve the whole
choice in the accessible value and on hover.
The About row stays one line, with or without its mark, so a fault moves no row below it. The row always keeps `About`, the word that says what it opens; a
name that does not fit after it shortens by whole words (`⚠ About Ashen…`).  An open package About row uses selected fill with no selected category; choosing a category restores it. About is followed by the manifest name. A manifest is never
counted or listed as an entry, even when unreadable. Keep its warning on About and in the file issue
count: About marks any problem the header counts in the manifest, such as a first heading that differs from the
name, not only when the manifest cannot be read. The mark has the fault's tone: the error icon for a manifest
that cannot be read, the warning icon for a deleted manifest or another problem. New packages write `Package.md`. Existing `Module.md` files keep their name. Messages and repair
actions for existing files name the real file. A deleted manifest uses the registered package name
as its reader title and `<package name> · Manifest deleted` on its owner line. Offer `Show folder`;
show no file name or `Show file`. Keep the neutral missing-file warning and shared message action.
Plain prose with no front matter and no `splat_` lines stays a README, even in `Package.md` or
`Module.md`. Writing the missing manifest uses `Package.md` if free, else `Module.md`; refuse the
write if both names hold notes. Never replace a README. Empty files, front matter and malformed
Splat fields stay in repair. Manifest repair selects the package scope and its warning About row.
Draw the manifest error as a typed body fault (`BodyFault`, ruling M20; `library::catalogue::repair_notice`) with one
repair: `Replace with a basic <file>` when a manifest file is there, `Write the manifest again` when none is, or
`Fix in editor` in Read when there is no recovery. In Source with no recovery, the fault alone. What
replacing keeps and replaces is that repair's help line (`Repair::help`, ruling M8): muted `Small` words `XS` under
the repair, at the fault's words, wrapping at the fault's width, not at the repair's. In Source,
keep the manifest's recovery action and its consequence directly below the error in the
footer, at the message text edge. They depend on the saved file, so they stay while the DM edits.
Show the chosen and total entries with any required entries counted separately. Offer `Use whole package now` with help that it saves immediately and includes future additions
until the DM chooses the whole package, even if every current entry is available. New entry and
Copy explain when the whole package already includes the new note. Keep the result
and Undo in the pane's message footer, like manifest-write results (see Files and recovery). `Undo package
choice` puts the campaign's choices back and leaves only when that write works: a campaign file that cannot be read or
written keeps the result and its Undo, with the error, so the DM can try again, and so does a reload while it cannot be
read; only a read that shows other choices ends it. Choices changed since end it with
`Campaign choices changed. Keep them and edit the package choices in Campaign.`, as a reload would. Omit the entry breadcrumb and Engine support. Empty package counts have no separator.

Use `kit::page_header` for Library. Show the scope total beside the title when nonzero and
the page is at least `READER_MEASURE` wide. Follow the count with `New entry…`, `Manage packages…`
and any file status link. Put `Reload from disk` last. With no campaign open, show the page’s purpose,
explain which actions need a campaign and give one quiet
action, `Add campaign` or `Open a campaign`. The second action opens the rail switcher in place.

Reload from disk in Campaign's Packages also checks the index that Library uses for link
warnings. The validation count gives the number of files to fix. Count a file once for any combination of
validation messages, broken links and duplicate identities. Count both files of a duplicate identity.
Use the most severe fault's tone. Show the amber warning icon unless a file cannot be read.
Then show the red error icon. A file is
its owner and its path, so two packages that each have `Rules/Watch.md` count as two files. In the
menu, link each file problem to its entry or the package's About row. Use the reader's correction
when available and keep the original error on hover. Wrap long links. Leave problems without a
file as text. List files with broken links last, one link per file with the path and count.
Show up to five issues per page, even when several belong to one file. For multiple pages, show
`Previous`, `Next` and `Page N`. Only the popover scrolls. Cap its width at `READER_MEASURE`
and open it under the count. On multiple pages, keep the same width and put the controls
above the files. Keep this menu and `Packages` inside the column, clear of the
scroll bar and splitters. While a load or draft blocks opening a file, show the reason once
and list the files as text. For a draft, name the entry that needs a decision. Check again
on press so a stale row cannot open a different file.
When two owners have the same path, the message and link name the owner first (`Ashen Marches ·
Rules/Watch.md`). Unreadable notes use `Cannot be read`. Rows name
their kind, path and error line; the owner line says Cannot be read. The reader's title is the file name, and its
error says `this file` (`Splat cannot read this file as text.`): the file line names the path once. Messages away
from the reader keep the path. An entry row marks every fault the header counts in its file, one mark for each
fault: the icon in the fault's tone, then a short cause in the row's muted words. A file that cannot be read is an
error (the error icon in the error colour, then its cause or `Line 4`); every other fault is a warning (the warning
icon in the warning colour: `Same entry in two files`, `First heading differs`, `1 broken link`, `Needs fixing` for
any other). Each known repair cause is named: a duplicate whose first heading also differs says `⚠ Same entry in two
files · First heading differs`. Where two packages share a name, the folder that tells them apart comes last, as on the
reader's kind line (`Creature · CR 1 · Ashen Marches · ashen-marches/`); when the line does not fit, the words before
the folder shorten, never the folder. In Source, each broken link the row counts has its own warning with its
line (`Line 17: This link names no entry.`); the link Campaign sent the DM to fix keeps its longer words. When each counted problem of a file is a link to a missing entry, the row says `⚠ 2 broken links` only. About and
Lookup rows draw their marks in the same tones. Opening one from a roster selects its
kind under Cannot be read and opens repair. Repair errors use file line numbers. Source opens with
the caret on the line to fix and scrolls that line into view. A repair draft's error and its save-row state
come from the draft as it is now, checked as Save checks it. So does every other draft's: a ready state
(`Unsaved`) means Save would accept the draft, and a draft that parses but that Save refuses (another UUID,
kind or key) says Invalid with Save's reason, and Save and Ctrl+S are blocked with it. These checks never read the disk.
A Save that fails on the disk (a read-only file or folder, a write error) is an action-time failure: the state
slot says `Not saved` with the error icon, and Save's own reason sits where a refusal's reason does. A read-only
file or campaign folder names the next step (`This file is read only. Make it writable, then Save again.`), and the
owner line says `Read only` with the lock icon for as long as that failure lasts. It belongs to
that draft: the next edit, another entry or a Save that succeeds ends it. Each reason Save would refuse it (a YAML fault,
a UUID or key that another entry uses) is the error, with Invalid. Once Save would write it, the error goes and
the state says Unsaved. The owner line and the row keep Cannot be read until Save. A fault that is not in the text (another identity, a
deleted manifest, a file that is not text) stays until the file changes. Repair reloads campaign use at once. Validation
messages also update after encounter or group edits.
Other readable files stay available.

A deleted draft says `This entry’s file was deleted on disk. Your draft is safe until you choose.` and shows
`Your draft`, `Save my draft again` and red `Close entry and lose draft`. Show `Closed “Ash Exposure” and discarded its draft.` with `Undo close Ash Exposure`. Its file line keeps
the path and offers `Show folder` for the nearest folder still there: no link offers the missing file, and no
Edit in Obsidian. The message names entries that need the deleted note. Undo close gives back the draft, the
entry's campaign use and the header count as one step. A moved draft shows the new path, then the muted old folder (`moved from Rules/`), then
`Show file`: no link splits the statement about the path. Its warning says saving replaces the text at the new path, and its two buttons
name the choices. File actions use the new path. Offer `Save my draft to its new path`; saving checks the disk ID to
prevent a second file after a move.

The mode control says `Edit Markdown` for local entries and `Source` for books. Source mode has one frame at the remaining pane height. All four edges stay visible; only text scrolls. Read
mode keeps its outer body scroll. Form headings use text colour and an `L` gap; labels stay muted. New entries
start in their kind folder and use `FORM_WIDTH`. Below the fields, show `Will create <path>` or the
reason creation is blocked. Put Cancel or Discard before Create entry on the next line.
Once the note is written, show its result and Undo even if the path changes before the editor opens.
Explain any path or campaign choice failure. Do not open or undo the note through a symbolic link.
Before Undo, check the paths of all the files together, including any campaign choice.
Reveal the selected row after reload. Open New entry with focus on Entry name from every route.
Suggest all folders before the DM types.
Changing kind replaces only the default folder. A changed path ends a prior collision warning.
When a draft blocks creation, name that entry and offer `Return to editor`. Keep the new
entry's fields. Discard names the new entry and leaves Undo. New entry and Copy use the same
folder help and suggestions anchored to the whole field. After creation widen only filters that
hide the entry. Show `Created “<name>”.` and `Undo create <name>`. For a creature, focus its blank
Armor Class cell. Show hints for empty Actions outside the file.

Reload from disk and Manage packages each have a button in the header. Close Manage packages
from the foot of the form. Clear folder removes the path without clearing New package.
Enter in a package field runs its section's ready action. New package shows the parent folder and the path the name will give
it. A reserved name asks for another name. Put Unregister on each package row. Check all
registered campaigns and the original package folder when the DM presses it. Ask first if a
campaign needs the entries, a check is incomplete or Undo cannot restore the registration.
Name the affected campaigns or the failed check, the number of entries and the folder that
keeps the files. Name Campaign.md directly. Include folder or file paths when names repeat,
including in the result and Undo. Offer `Keep the package` first. Otherwise unregister at once. Keep Undo in both cases.

New entry, Create package and Copy to a package default Choose for this campaign to on. Help states which
selection will be saved. A package entry distinguishes chosen, required and unchosen.
Say when no campaign is open or its choices could not be read. `Choose for this
campaign` saves the missing choice. It is a toolbar action (folded into More with Copy to… when the toolbar is
narrow), so it never sends the file line's path to a second row and the title keeps one place. Empty campaign entries offer one primary New entry… action and link to the campaign’s available entries with
`entry you can use`. An open draft or file conflict keeps its reader beside an empty list.
Both Add package in Campaign and Manage packages in Library wait for that draft.
Use Library draft in the rail to return to it. If that editor cannot open, the saved drafts
menu offers Review with the package and file. Copy draft takes the exact words. Discard removes
only the reviewed version and offers Undo while that source is free.

Missing dependencies take the shared fault form (`fault_words`, M0044): one owner heads them, with the line of the
row that links the missing member in its notes when the reader finds one, then what it needs and why:
`Lost Patrol · line 13: Needs Scout, which was deleted.`; without a known name, `Lost Patrol · line 13: Needs a
creature that is not in this campaign’s packages.` A member needed by several entries names them all in one sentence
(`Devil, Elf, Fiend and 1 more need an entry that cannot be found.`). The repair opens Source with the caret on the missing link's line. The warning names
the line and lets the DM return to it. The guidance belongs to its entry: when another entry is selected, by any path, it ends. The link is found as the reader reads the member's Creature cell, never by
matching its id in the text, so notes that mention the id are not the repair. Link repair to the
referring file; keep raw references in Technical details. A removed package is named without claiming its file
was deleted.

### Lookup and copies

Use the same search controls for World, Lookup, its tile and the canvas’s
**Add note**. Keep the words, caret and Undo in the original search field.
Offer **In place**, **Note type** and **Mentions** under **Filter World notes** in Lookup.
Label active filters **World notes** or show **World** beside the count in the tile. In World
put them under **Edit search** in **Filter notes**. Use **Insert type filter…** to add a
condition to the search. The separate **Type** choice filters the list directly.
The menu starts a quoted value so the DM can type a name with spaces.
Typing `in:`, `type:` or `mentions:` at the start of a word offers the same
choices. When typing the filter directly, quote names with spaces.
While the value is unfinished, ask for a choice before reporting an empty
search. Show paths for names that match more than one file. Up and Down
move through the choices. Enter takes a choice. Escape dismisses the choices
and leaves the search open. A chip removes only its own filter. Wrap the
chips so their values remain visible. In World, put the removal actions for typed
conditions under **Edit search**. The Filter button counts typed conditions and list filters together.
In the Lookup tile and the canvas picker, keep the count on the button and the
removal actions in its menu.

A query with filters searches World notes. Require all its filters and its
free text. Use the current Place and its nested places, the note’s type or
the names and links that World lists under **From other notes**. Use only
the free words for highlights. Keep creation actions out of a filtered
search, even while a value is unfinished. If an edit takes an open note out
of the results while the list is closed, keep it in Lookup and show
`Outside these results`.

Lookup searches built-in rules, every registered package, campaign entries, session notes and
the timeline. `Open in Lookup` shows a creature beside the Library, including a creature the
campaign has yet to choose. Reading it does not choose it or enable it for play.
In either reader, offer `Start fight` on a creature the campaign uses. While a fight is open,
offer `Add to fight` in its place. Show the run’s result and Undo in the Library footer while
that creature is open and its addition is the run’s latest step. The Library toolbar puts these actions
in More when space runs short. In Lookup, show the Back and Forward shortcuts in the arrow hints
only while Lookup owns those keys.

In Library, `Make NPC note` creates one World note with a link to the campaign creature.
Open the NPC in World with the creation result and Undo. Undo removes only the unchanged
NPC when no links or drafts need it. The creature stays in Library.

Lookup starts with five results, or six if exactly six match. Select the open result.
Down or Page Down past this preview expands it and keeps the keyboard in place.
Do not cover the reader with a second preview of that result. A sole open result closes the list.
Show exact titles and aliases before headings, even when a heading has the same name.
When two World notes match the exact title or alias, show their types and paths.
Keep the list open and leave both rows unselected until the DM picks one.
A continuous search and its arrow previews make one visit. Rank exact titles across entries,
sessions and events before matches in their text. Both the tile and panel use the session folder’s
last read, the open draft and the current timeline. Follow the files that changed. Keep image
and link resolution relative to the source. A press on a line under `Found here` takes Find
to that occurrence in the note. Keep at most three short excerpts around the matches.
Open this session takes the DM to the chosen occurrence.
Back and Forward restore the query, its result and the reading position. A deliberate link to
a heading keeps a separate position even within the same file. Back, Cancel and Escape dismiss
an ambiguous link choice before leaving its source. Show the original link above its choices. On reopening, find the
selected row by its file and heading, session or event. Expand the list if necessary to show
that row. If it no longer matches, leave the selection empty. Changing campaigns clears the
previous search, matches, reading positions and history before the new index loads.
The panel and tile use the same 40 px rows. Put the Body name and muted Small details on the first
line. Use the second line for a muted Small excerpt. Centre the first line when it stands alone.
For entries, use the reader's visible text, including summaries, creature actions, link labels and
table cells (`4 · Wolf`). Omit hidden data, comments, source metadata and repeated titles. World
notes use the lines their reader shows. Find the first matching line once per drawn row and keep
it with the search (`matching::match_line`). Mark matching words in both lines with `kit::marked`.

Fold Recent into a `Recent (N)` button while reading an entry. Hide it on the generated card.
With no words and no open entry, Lookup lists under a `Recent` label the entries and found notes this window opened last, newest first,
each place once, at most five (`Lookup::recent`): they are read from Back's trail, its one record of what it showed, and a
press opens one as a result does. Two rows of one title each add, muted, what tells them apart (the entry's type and
source). Clear leaves the entry it takes off the screen on that trail; a press on the entry Back would open, from the
empty reader, is that step, so Back then goes to the one before it. Campaign entries add `Campaign` and package
entries add the package name. In Lookup and Library, a built-in entry adds `SRD` when a campaign or package entry
has the same name. Shorten metadata only, by whole parts; hover and accessibility
keep the whole row. The kind and other parts before a fault go first, then parts after it. The file, which tells
duplicate rows apart, stays whole while the fault shortens to whole words and then to its warning mark; only then is
the file cut. No cut is inside a word, and a cut ends with `…`, never on a separator. Results never scroll sideways.
Clicking a result or pressing Enter on the active row closes the list and moves the keyboard
to the reader, where Ctrl+F opens Find. During a search, Enter accepts the first match when it
arrives unless the names are ambiguous. Then keep the list open for a choice. Escape or
another search cancels the request. With no matches, Enter keeps the advice visible.
When Conditions needs the room on Run, return with Ctrl+K to the same reference and list state.
Scrolling the reader keeps the list in place. When a roster accepts a dropped result, its row menu
offers `Add to roster` through Shift+F10 or a right-click.
While the list is closed, the quiet `Show N results` opens it again. For a sole entry or Timeline event, put a
down arrow beside the search instead. It reveals the row for dragging or copying its link.
A sole session already on screen has no such action. Use Timeline’s Copy link on event
rows and in the reader, including its Splat-only warning for a day. A heading in a typed World note has its
own row with the file path, so two copies with the same name stay distinct. Copy link and a drop both
check the file and the heading before writing the link. An action that shows hidden items starts with a verb; a bare count reads as a
label. Its accessible name stays `Show the results`. `Show all N` is quiet and lists every match in place,
in Lookup and in Arrivals: a scroll list at most eight rows tall that follows Tab and the arrow keys. New words
return to five. The `Show all` line takes the space of one row. With six matches, show all six
and omit the button. Offer Clear for search words and Clear entry for an open entry or note
when the search is empty.

Keep Back and Forward arrows and Close on the title line. Keep both arrows in place. Disable an arrow at the end of its trail. On Session, the eye button `Keep Lookup open` keeps the panel open
across section changes. Reserve the lock for read-only files.
Offer `Open in World` for a World note, typed or plain,
and `Open in Library` for a Library entry. Keep the chosen heading. For a campaign
section, offer `Pin section…` alongside the whole note. Give written results
`Open this session` or `Open on the timeline` in the same header. Use the icon and
words on the title line if they fit with an `L` gap. Otherwise put just the words on their own
line at the text edge (`button::flush_line`), below the results rule and above the entry. When an unsaved
Library draft blocks the action, show `To open this in Library, save or discard the Library draft
first.` once in muted text above the entry. Omit that line when the action is available. Use
the Reader's prose role (`ProseCompact` in the panel) for found notes and rules.

An explicit transfer to Library closes Lookup. Open in Lookup keeps both readers open.
A Library draft leaves `Open in World` available. `Open in Library` works on the first visit.
Wait for the catalogue, then check the owner, path
and entry ID. If the file no longer holds that entry, name the file and explain how to try again.
Leaving Library or switching campaigns cancels the request.

With a campaign open and no exact name, offer `New NPC`, `New location` and `Create by type` under the proposed name.
Include **Plain note** in the type menu. Keep creation actions out of filtered searches.
When the campaign has locations, offer a place for typed notes and generated NPCs.
Keep a place with its card or search. Changing the search clears its place.
When other results match the words, fold those actions under `Create a new note`.
Keep the name in Search. Include it in full in both buttons' hints and accessible
names. Place the hint below the entire action row, or above it when space is short.
`Generate NPC` is a secondary button with the dice icon. Offer it on an empty search while no NPC is held,
even beside folded Recent. Scroll the name, fields and sources above the Save, reroll and discard actions.
Omit the row when there is no action. Keep the normal gap between the results or `Show N results`
and the rule above the entry. An unsaved generated NPC stays on screen until another entry or note
opens. Then show `✎ Unsaved NPC <name> · Show` below World's row (`world::page::unsaved_npc_row`).
`Show` returns to the card. A restart resets Lookup's place. Keep its unsaved NPC in the
campaign's [local drafts](#keeping-a-draft).

New NPC, New location, Create by type and Save NPC use the same creation result as World. Show `<name> created.`
with `Undo create <name>`. The result stays with the note and shows in both readers.

**Trackers** is a view of Lookup, never a third panel (F4). Ctrl+T shows it in the Lookup panel and Ctrl+T again
shows what Lookup showed before: its entry, its found note or its results; when Ctrl+T opened Lookup, the second
press closes it. Ctrl+K and the rail’s `Lookup` open the search with its words selected,
including after Trackers. Ctrl+K from another pane focuses Lookup. From inside the Lookup
search or reader it closes the panel. The Lookup tile stays open.
Ctrl+K in a note links selected words, changes a link or resumes an unfinished link or Create command
([Links in a note](#links-in-a-note)).
`Back` and Alt+Left return to the entry that Lookup held. `Find a tracker…` (Ctrl+F) always
filters tracker, instance, action and reminder names locally. Show a matching instance under its tracker.
A tracker or action match shows the whole group. Escape clears the filter and keeps focus.
`Lookup` (Ctrl+K) selects the previous global search. The panel heading has `Back` when Lookup
holds an entry and `Close Trackers panel`.
The Lookup tile has its own heading and no Close. Use a single scroll area. Ctrl+T restores
its position and the last tracker control. Focus the search when that control is gone. When there is no campaign or no rule in play, focus the setup action.
Show `Due N` above the notices. Leave `S` above the first heading. Show pinned trackers
first in note order. Use `Pinned` and `More trackers N` only when both groups exist and
the filter is empty. Start both open. Keep an invalid tracker in place with its name and
warning. Name the note, the field and what it accepts. Offer `Open note`.
Under `Coming up`, show upcoming day marks with the next known day and History.
Under `Finished`, keep each resolved single date with its day, outcome and History
even after a rewind. Use `Day marks` for dates with no known next day. Name a note with no members and
offer `Open note`. With no campaign open, offer `Add campaign` or `Choose a campaign`.

**Due notices.** Start with the notice's words. Give each table its own `Roll <heading>` button
(secondary, `icons::DICE`, `Read`). A blocked roll keeps its reason beside it in muted `Small`,
wrapping as needed. List its results below it in Body, indented by `L`. Match by table key even when
headings coincide. For repeated headings, use the table’s position and dice, such as
`Roll Encounters (2, 1d8)`. Show the names it rolls for below. For every named table,
show the next name and the number rolled until all names have a result. Keep results for a removed
table after the other rolls. Tick proposed changes by default. Finish with quiet `Done`.
Offer `Dismiss` only for a notice with proposed changes. Explain that it ends the notice
without applying the changes. Undo of either choice restores the ticks. If a restart lost those choices,
leave all proposals on the reopened notice unticked and ask the DM to choose again.

A jump from the rail, `Show notice` or a Due row uses the active Lookup tile in Play. Otherwise the panel
takes the place of Notes. Leave Arrange alone. Scroll the first available roll fully into view and
give it the keyboard. If no roll is available, use the first checkbox, then `Done` if there is none.
Show the ring even after a pointer press. Tab still reaches blocked rolls. Keep focus with the
notice when another row goes away.

Keep a day mark’s name and History above its instructions when due (`Day 32: …`). Group days
due for the same mark in one row. The quiet `Done` action names the oldest day (`Done: Day 32`).
Distinguish notices with the same name by threshold and tracker in both the row and the action’s name.
For several days the menu names the count and series, such as `Dismiss 2 days of Market`. A notice is due when the value reaches or passes its mark. When a later change takes the
value back below the mark and no entry anywhere in the ledger names the notice (no roll, `Done` or `Dismiss`), the
notice ends, and the result line of that act (a press, or a `Done` whose ticked change did it) adds `<name> is no
longer due.` Nothing is written for that; Undo of the change brings the notice back. A notice with a roll on it
stays, whatever act or outside edit puts the fall before the roll. Day rows come first, oldest day first,
then the notices of marks at a value. While day marks are in play and the day count is not known (`Timeline.md` cannot be read, or it changed under a
Timeline edit that is not saved), the top of the scroll area says so as a small error in the Timeline's words, then
`No day mark shows until the Timeline is read.`, and no day row shows. With `for:` each roll is for the next name; after the
last name the button is off and says `Each name has its roll.` beside it.
Each open table also accepts a physical roll for the next name. Enter or `Use roll`
checks the range before it records the result. Find matches the whole notice and its results.

**Tracker values.** In Pinned and More trackers, let the Strong name wrap beside the value button.
Indent each `per` instance and its actions by `L` under the tracker name. Keep the right edges of
the current values aligned in `Numeral`. Reserve room for the widest goal, show `/ goal` in muted
`Small` where present, then a muted edit icon. The hint and accessible description give the current
value and any goal. Tab reaches every value, including one without quick actions.

Put secondary `Read` actions below the value, starting at the name's edge. Wrap with `S` between
buttons and `XS` between rows. Allow for the focus ring. Shorten a label that exceeds the available
width. For fixed actions with the same label, append what each does, such as `Tip (+2)`.
If repeated names would give two amount fields one owner, show the first and explain
the problem beside it.

In Trackers and the Quick actions tile, list the effects of an action with several changes
or a change to another tracker or line in its hint and in the tile settings. End an action that asks for an amount with `…`.
Reserve the width of its name, `S` and the `Amount` field. Keep the name beside the field
while typing. Shorten the name as needed. Show `Enter` inside a number field.
Enter applies the number. Invalid input keeps the typed words and shows a warning below
the control. Align other actions at the top. Escape cancels the command and leaves Lookup
open. A change of focus keeps an edited command open and does not submit it.

When a quick action in Trackers or its Undo changes the notices above the list, measure how far
the start of the list moved. Adjust the scroll by that distance so the action stays under a still
pointer. Give back spare room below the list as the DM scrolls up. A jump to a notice clears
the adjustment.

The results sit in the view's message footer (`Footer::outcome`), pinned at the panel's bottom edge
under a hairline while the scroll area fills the panel: the last act of the session being played as a success message in sentences
(`Seals for Party changed to 1. First seal for Party is due.`; two notices with one name say their marks, `Bell at
20 and Bell at 40 are due.`; an act on a notice says what happened: `Bell is done.`, `Rolled 5 on Rival Track for Old
Guard: Moves one room on.`), then `Undo: <label>` (its words at the message's words, its icon in the
message's icon column), which names the act. If Undo would also remove later entries,
show their count in the label. On press name each result and its session, with `Cancel`
first and `Undo together` second. Use this same review in the DM screen footer.
A value change offers `Show notice` beside Undo while any notice it raised is still due. This includes
earlier typed values with their own Undo. Check the result and the session being played again on
press, then jump to the first such notice. The jump records nothing. `Done` also reports
the values it changed and links to any new notice. Reserve the shortcut's width while a
field owns Ctrl+Z. In a narrow panel put `Add to Timeline` in the result menu when it
would wrap. The action makes a Major event with the act's label and line in its title
and its result in Notes.
Keep each event and its Undo with the tracker entry that added it.
Keep the tracker result and its `Show notice` link. Add `Added to the Timeline.` with `Show event`
and `Undo add`. Explain that the DM can undo the tracker change after undoing the addition.
When an amount is invalid or an action fails, introduce the previous result with `Last change:`.
That Undo is the Timeline's own result for the event (the Timeline shows it too): it ends at the next act on that event, a change of the event in the file, or the end of the session, never by time; while the Timeline cannot save that event, it says the Timeline's own words as an error (`The timeline was not saved. <reason>`) with `Undo add`, and the event waits in the Timeline's draft. Why an act pressed in Trackers recorded nothing shows on
the result line too, above the last act, until the next act or until the ledger is read again: a refusal as a
warning, and a failed save as the error `Trackers.md was not saved: <reason>. Nothing was recorded.` A press is
for the session its view was drawn for (an amount, for the session its field opened in: `trackers::view::Asker`);
when another session is played by the time it is written, it records nothing and says `Nothing was recorded for
<action>. The session being played changed. Press it again to record it for this session.` The result line
is drawn before anything else of the view, so these words stay in view when the row pressed went away. Nothing
waits after a failed save: the DM presses again, and a number typed for `add: ask` stays in its field. When
`Campaign.md` or `Trackers.md` cannot be read, name the file and show no tracker
(`PagePlaceholder`, with `Try again` and `Show file` for `Trackers.md`). When one rule
cannot be read, keep independent rules available. Flag incomplete counts in the rail,
the Due tile and Trackers. This includes a change outside the number range and a
schedule with more than 30,000 open days. Keep History available for that schedule.
Show its next day only after Splat can count all open days.
At the end of the list, report missing notes, unusable day
marks, uncounted entries including names missing from a tracker, and values below
their minimum. Link back to the rule when known. With no house rule note in play the view is the empty state
(`empty_state`, the bell): `No house rules in play`, `Turn one on to see its trackers here.` and one bordered button
(`Action::secondary`) that `trackers::view::house_rule_step` chooses, the one function for both places: with house
rule notes, `Campaign → Rules and runs`, which shows that tab; with none, `Make a house rule note`, which writes
`House rules.md` (or the first free `House rules N.md`) at the campaign's top with an invented example tracker and puts it
in play: one write of the new note and of `splat_in_play` in `Campaign.md`, and nothing else. Keep the page in place. Show `Made House rules and put it in play.`
with the note's file, `Edit rule` to open the source in Library and
`Undo add house rule note` in the panel or in Rules and runs. The
Undo puts back both files' bytes, or refuses when one changed. The result ends at its Undo, at the next made note and
at another campaign. It waits while Rules and runs has unsaved changes, and for the same reasons as Save (an open
encounter draft, an open run): one function (`settings_wait`) answers both. The rail then says nothing about trackers. In Campaign → Rules and runs, **House
rules in play** has a switch for each house rule note, and its help line says `Trackers (Ctrl+T) shows the trackers of
each note in play.` A campaign with no house rule note shows `Make a house rule note` there in its place.
A tracker value button and its field share the same width and height. The accessible
name of a grouped value includes the tracker and the group, such as `Set value: Seals · Old Guard`.
Enter, Space or a press opens the field with the current number selected. Enter sets
the number. Undo remains available for that line until the next change on the line,
including under older results. A refused value keeps the field and the typed number.

**A tracker's history.** Put one clock icon at the right edge, named `History of <tracker>`.
Place it after the pencil, or on the group heading above a column of empty slots.
Open its house rule note in Lookup, expand the matching history and focus its heading. Back
returns to the same History button. Keep Trackers out of Recent. Histories follow the words
of each house rule note in play.
Show the note's problems first as `row_fault` warnings. Include unusable definitions, values
below `min` and notes that moved or disappeared. Give each tracker and day mark a collapsed
`<name> history N` heading with its entry count. Folding belongs to the reader.
Show `Start: <value>` or each instance's start value in muted `Small`. Group consecutive
entries by session in a fixed column. Leave the column empty on subsequent lines. Mark
the current session, entries with no session and a `Missing session`. Give the full session
identifier on hover. Show entries
in ledger order, one control high. Each row
shows the entry's words (shortened with `…` and whole on hover),
the value it left as a right-aligned `Numeral` (`number`), and the row's `Delete tracker change` menu action.
Show the action and the affected values before deletion. For a group, name the total number
of changes, including any dependent entries. For later actions, show the session and
result of each before `Cancel` and `Delete together`. Check that the same changes still apply on press.
Each row has the menu to keep the values in one column. During play, the current session's entries
disable deletion and say `Use Undo in Trackers for a change of this session.`
Rows marked `No session` allow the usual deletion preview.
Only the rows inside the reader's clip are laid out and drawn. A row's words that do not fit end at a whole word with `…` (`words_that_fit`), whole on hover and to assistive technology, fitted once for each change of the trackers and of the row's room. Deletion takes the entry, the others of its press, and the entries of the notices
it raised, and the reader's footer names the line and the change that went, so two rows with one label differ:
`Deleted “Take seal: Keyring +1”.` (a tracker without lines gives its name, a notice's press its label, `Deleted “End
of month, Day 32 done: Crowd Favor +1”.`), with `With it: …` for what went with it, then each notice it took off the
Due list, as an act's fall says it (`First seal for Keyring is no longer due.`), and offers
`Undo delete` for each deleted group while the note is in play. A refusal (the entry
changed or is gone on disk, or a notice or a roll on a notice depends on it) and a failed save are the footer's reason line. When `Trackers.md` cannot be read the
reader names it and shows no history and no value; when `Campaign.md` or a note in play cannot be read it says
so. A note in play whose file is gone or moved keeps its problem and a click's refusal in its reader. A note not in
play, and a campaign with none, show nothing here. The rows are worked out when the ledger or a
definition changes, and a collapsed section draws nothing.

The `Copy “<entry>” to…` dialog starts with the original name selected. `Copy to…` needs a
campaign or package destination. It shares the destination rules with New entry and gives its reason on the
[toolbar action](#entry-reader-rules). Keep Copy visible with its reason while blocked. Once the plan is ready,
Copy and Enter in Copy name save the reviewed files. Changing advice stays below the fields. A name link
prefers a campaign copy over its original. Other matches can ask the DM to choose. An ID link keeps its
target. A renamed copy changes its first H1 only when it matches the source name.

Escape or Keep draft saves the fields locally for the source file. Discard draft resets the
fields and offers Undo discard. The saved drafts menu lists each paused copy by its source
and destination, even if the source moved. Reopening checks dependencies again and never submits a copy.
Inspect a destination once while editing. Check its registered identity again before writing.
A missing or changed manifest blocks Copy. A broken note unrelated to the copy does not.
For a failed dependency check, keep the failure through edits and offer Try again. Identify the
campaign and its folder if Campaign.md belongs to another campaign. The preview names each file.
It explains one dependency with “Also copies <entry>, because <source> links to it.” For several copies,
say “because a copied entry links to it.” Show the Markdown below its properties.
Expand Review files and fields to read each output, including its properties and changed links. `Copy <count> entries`
includes all the files, reconnects their references, and stays beside Cancel below the scrolling review.

Completion and the Library’s Undo identify the destination and folder. Edit the copy opens it in the editor.
For a different campaign, show the file and name the campaign to open instead. If choosing the package entry
fails, keep the saved copy, refresh Library and offer Retry campaign choice. Its Undo covers all the files
written, including a successful retry. `Copy again to…` selects the name and asks for a destination.
When the copied creature can join the open draft, Add to that draft is the primary completion action.
Library names the source of the addition and offers Undo add and Open draft. Undo copy waits while the
open roster uses a creature it would remove. The saved creature’s toolbar also offers Add to the open
draft, including after Edit the copy. Both paths use the roster’s own Undo.

The warning action (`Copy Captain Varra to Ashen Marches`) copies and reconnects one entry; its result
names both in the button's words (`Captain Varra copied to Ashen Marches and linked.`), and `Undo copy Captain Varra`
(the whole label where its line has room, else `Undo copy`: ruling M9) restores the reference and removes the
unchanged copy. If the copy is missing, name the file Splat cannot find. If the copy has other
bytes, keep it and explain how to change the link in Markdown.

## Files and recovery

When a single save finds its input missing, keep the draft and ask the DM how to proceed.
A batch or Undo has no new words to save. Refuse it and name the missing file.
When another file occupies a new path, say that the file already exists.

Move a single session note to Trash at once and offer Undo. Ask first if deletion is
permanent or covers several files. Show which files will go and what will stay.
For a session deletion or package unregistration, bind the answer to the object and the open
question. Ignore an answer from an earlier question, even for the same object.

Splat reads schema 2 and Timeline version 2 only. A file with another version is an unreadable file: name its
path and the reason, as for any unreadable file. Reading and polling write nothing. `splat check` reports
schema-2 flags and unreadable files by path and line, and opens no window. Malformed
flat properties stay on disk; a line warning keeps the note available. Campaign packages use tasks; a toggle
changes one character. Rule choices, group members and saved rosters use tables. Bad cells name their line and
stay on disk. Encounter and group notes forms show DM prose with managed tables outside the form. New files
use the entry name. End fences use folded Splat data callouts; empty defaults need no fence.

On window focus, check campaign notes and registered package folders. Reload changed catalogues; compare the
disk text when a draft's file changed. Duplicate identities keep both files visible with a warning. A roster row and its message give that fault the
same warning tone; only a file that cannot be read is an error, and both block a fight. Saves
write only the open file. A renamed copy comes first, otherwise the newest file does. Encounters block
ambiguous creatures; Open in Library opens the first repair action's file. Encounter search names hidden
duplicate notes and offers file-specific identity repair with Undo.

Library and creature repairs say “These two files claim to be the same entry,” with the file names.
World note repairs use “note”, including in Encounter search, their actions and Undo.
The duplicate repair has one form on Library, World and Encounters (`world::DuplicateIdentity`, `separate_choice`,
`duplicate_consequence`): the warning, then one repair per file, each with what it leaves its users (the encounters
that use the entry, or the note's existing links) as its help line under it (M8). Library says it in its footer (a
`Notice` with its choices); World's reader and the encounter search say it in their body (`BodyFault`).
Sessions use “session” for their repair and Undo actions. World rows say `Same note in two files`, including in Lookup. Other rows say `Same entry in two files`. World repairs say `Make <file> a separate note` and offer `Undo separate note`. Other bordered secondary repairs say `Make <file> a separate entry`. Library, Sessions and the encounter
and group editors keep one result and Undo per separated file. Show the newest first. The footer button
says `Undo`. Its hint and accessible name give the full action. For one repair, the message gives the file
name. The full action is `Undo separate entry` in Library, `Undo separate session` in Sessions and
`Undo separate <file>` in the encounter and group editors. For several repairs, the message and the
full action give the path from the folder. Use full paths when two folders have the same relative path.
Each repair choice keeps the campaign or package, its folder, the relative path and the ID the file claimed.
Check these before saving a draft and again in the bytes to change. Check every file of a folder repair before
writing the first one. If a copy no longer matches, name the file and leave it alone. In Sessions, also refuse
a copy outside the current session folder.
A successful Undo, a new action on that file, a save of that file or a reload that confirms a change
ends its result. A failed Undo keeps the result and says why. In the encounter and group editors, the creature search shows the
campaign’s repairs and any failure in the editor’s footer. Folder repairs use `separate
entries` and `Undo separate entries`, with one guarded Undo per owner and folder. Only the original campaign folder shows
its repair and accepts its Undo. A shared package keeps its repair wherever that package is registered.
In Library, each single-file
or folder choice states which file or folder an encounter will keep or use, in its help line (`Choice::help`, ruling
M8), which the typed message draws: muted `Small` words `XS` under its own choice, at the message's words, then `L`
from that help line to the next choice (`M` before a red one). Library, World and the encounter search draw them in the
duplicate repair's one form (M0178), the choices starting at the message text edge, not at the warning bar. In Library the duplicate warning and its choices form a section below the reader or
the editor. Open it at first. Let the DM fold it while comparing the files. Keep other warnings,
heading fixes and results in the footer. These include package use, a manifest write, a file or
folder repair, the offer to change links after a rename and its result, a copied package's
registration with `Use the copy in encounters`, a package entry's `<entry> links to <name>, which is in this campaign only. Another campaign that uses <package>
will not find it.` with its copy
action and result, and any page error. When opening an entry widens the scope, the footer says
`Scope is now All sources, to show <name>.` This notice stays until the DM changes scope, searches,
goes Back or Forward, or changes mode. The footer keeps results and recovery actions
clear of the editor. A result with a live Undo comes first (Discard's, the heading and stat
fixes', a write's), because a broken file's reason never clears after Discard or Reload; then Save's reason (a repair
draft's parse error with a broken manifest's recovery, a refusal before the write, the disk's failure); then the
notices: results with no Undo, the link Campaign sent the DM to fix, each broken link, the first heading, a stat line.
With none of these, the footer says why other actions wait for the draft, as an info message
with its bar and icon. Keep the footer below the empty reader or a form in its place, with
Remove's `Undo remove <name>`.
A file that changed on disk keeps its results, its duplicate warning and the page's error in the
pane's footer under the comparison, which owns the pane's body; its own warning and choices stay above it. Every
Library footer is a typed `Messages` footer: each kept result is a line of its store with its ticket, and a press acts
by that ticket (M-L0.4b). Each repair choice of the duplicate warning (`Make <file> a separate entry`, `Make all N
files in <folder>/ separate entries`) says in a help line under it which encounters keep or will then use which files
(ruling M8). The link offer after a
rename and its result belong to the renamed entry: they show only in its reader, stay hidden while another entry is
open, and end on its next link update or saved edit (a saved edit ends the earlier offer whatever it offers), on
Undo, or when a file the update wrote changes on disk. An offer is checked again on every load and before its write:
its entry still has the new name, and neither name names another entry, or it goes and writes nothing.
The Library uses its index to count links and select the files to check. While a worker checks
the folders and prepares the changes, Update waits and says why. Leaving the entry, changing
the catalogue or starting a draft cancels the check. The offer stays while it still applies. Just before
the write, Splat reads the entry's own file from disk; if it no longer has the new name, the update writes nothing
and says `No links were changed. This entry changed on disk since it was renamed. Reload from disk, then rename it
again.` Each linking file must still hold what was read. Splat skips a changed file and names it.
Undo restores only the files that update wrote, so another entry's link update stays. After Undo the links say the
old name again, so the offer comes back in the result's place; pressing it again is a new update with its own Undo.
An `L` gap separates choices. Name the folder when filenames match. Making an entry separate also sets
its name and matching first heading to its file stem. Other actions name encounters whose source will
change; results explaining which entry an encounter will use are Small muted text below the action.

## Campaign

Campaign's header counts chosen entries only. Put `Reload from disk` last in the header
on the Packages tab while the selections are clean. Flags appear once in the content issue
count. Use the warning colour and put the icon before the words (`⚠ 1 content issue to repair`).
Remember whether the DM collapsed the list. Encounters uses the same helper, words and size. A missing entry counts once even when it is
the only issue. When encounters have broken references, append their count after the total
(`3 content issues to repair · 1 affected encounter`). The expanded list names the owners
and gives the missing entry’s name when known. Each repair that opens Library names the
entry and the affected line. For a group or encounter, Repair goes to
the member row that holds that link, even when two repairs open the same file. Each flag's
repair choice and file line start at its words. Put `Save selections` directly below the tabs,
before notices, repairs and review. Its clean state says `Selections saved`. Beside Apply, say
`Saving selections leaves these changes for review.` If Apply is blocked, show its reason there.
Ask the DM to tick a change only when there is an available checkbox. During a new check, show
its progress and block Apply. When every row is blocked, keep each reason, omit Apply and explain
that the entries stay in the campaign. Show what Apply does above available rows.
List the changes that can apply first, then the unavailable changes with their reasons and
disabled boxes. Count only available changes in the rail. Its count opens Packages at
the first change. The Campaign link still opens the last tab in use.

On Packages, give the Ctrl+S hint to the focused repair or package choices.
A closed repair cannot take the key. From navigation, omit the hint if the target is ambiguous.
Place Repair below the message at its text edge. Each repair replaces only its own diagnostic.
The rail names a repair separately from the selections draft and reopens its editor. Offer a
file menu for several repairs. While a selection draft is open, a choice on another page waits
for Save or Discard. Adding a package without choosing it is still available. Check registration
overlap and namespace before making any folders.

Keep the save row visible while scrolling. Give the package list and its entries the height
below notices, repairs and review. Each list scrolls in its own column. The review shows
whole rows and offers Previous and Next when the list is long. Show more rows in a taller
window. Keep the notices, repairs and review in one scroll area with room below for the
package columns. The pane brings a control that gains focus into view.
Pin the footer below the lists. The footer holds every live result with an Undo (a
bulk package selection, discard, a written Campaign.md or manifest, a found folder, a removed package, each repair's discarded draft),
newest first, then each failed write and the page's errors, then the latest Apply result and the package warnings (a faulty manifest, a chosen package that is not available, with their
actions). Each Undo stays with its own object and action until it is used or its object ends it; a failed Undo
keeps it. Every live Undo, the page's and the repairs', shares one order, newest first, so a second repair's
Discard keeps the first one's Undo below its own. A campaign change ends the open campaign's Undos at the change,
also while the page is hidden. A plain result gives way to any newer result. The page's body ends where the footer
starts: the package columns clip their painting and their clicks to the page's viewport, so nothing of the page
shows or takes a press under the footer. Rows below it come into view as the page scrolls, by Tab or by a screen
reader's focus.
So no result, error or package warning moves the save rows, the repairs or the package list. A page with no package
list to show (a load failed: a missing Campaign.md, a load that stopped) draws its errors as its content, at the top
of the page below the tabs, where an empty state starts, not in the footer: a blank page with its only message at
the bottom looks as if it did not load. For a missing campaign folder, show its path once with
`Choose the new folder…` and `Create campaign folder` in that order. Offer `Try again` if a load stops. Keep unrelated errors.

Put `Add package…` beside Packages. It opens Manage packages in Library. An existing
Library draft blocks both ways to open Manage packages. Offer `Return to Library draft`.
Explain packages in Manage packages and in an empty list. Keep the width the DM chose
for Packages and give its entries the remaining room. Keep long entry names, details and dependency reasons on one line with
an ellipsis and full text on hover. Align the right edges of the save row, repair and entry
search. Leave `S` before the page's scroll bar.
Give `Save repaired note` room first at that edge. A long state (`Not saved. …`) or lock reason
wraps beside it.
Show the cause of an invalid note once, in the message above its repair. Opening Repair puts
the caret at the start of the affected line. Put a discarded repair's Undo in the footer.
A successful repair refreshes the dependencies and the Save check. Other repair drafts and
pending package selections stay open. The note
cannot be read, so the message, the repair's `Invalid` and that cause are all errors (R41), from the repair's one
diagnosis. Discard returns to the unreadable file, so its cause follows the result; the next edit ends the
result. Limit the repair editor to one third of the window height or 320 px, whichever is less,
to keep the save row and the first entries in view.
Below the repair's save row, an `L` gap and the package list's one hairline
separate the repair from the list; the repair adds no second rule. Invalid YAML uses plain words and marks the line to fix.
The reason above names the file, so the `Repair` heading has no path. A repair draft's save-row state comes from
the draft as Save checks it, as in Library: while Save would refuse it, the state says Invalid and Save is blocked
with the cause; Unsaved and a primary Save come only when Save would write it. Save's check without writing is the one World's repair uses (the path rule, YAML, identity,
campaign ownership). Each repair keeps its answer and asks again only when its draft changes, so the page never
reads the disk or parses a draft on an unchanged frame. A Save that fails on the disk (read only, missing, a write
error) is an action-time failure: that repair's state slot says `Not saved`, and its cause is a reason in the
footer (`Notes/Broken.md is not saved. This file is read only. Make it writable, then Save again.`), until its next edit, its successful Save, a reload or another campaign. The failure shows only there:
a valid draft says `The repair to Notes/Broken.md is ready to save.` The selections lock asks the DM to save that repair first. While the failure shows, `Save repaired note` stays open for a retry but is secondary; the next
edit gives the primary back. A refusal that Save's own check finds at Save is Invalid with its cause, never `Not
saved.` Another repair's edit, Save or failure leaves it. Each
repair editor's accessible name holds its file (`Note text: Notes/Broken.md`), in Campaign and World. A repair blocks the package save
only when nothing is known of its file: its properties do not parse, its bytes are not text, its reading dropped a value, or it
names what it requires by key or link. While such a file stands, no write of the choices drops one: Save selections, Ctrl+S
and `Remove from this campaign` wait, and say why. A note that fails a later check and names what it requires by id is known:
what it requires stays ticked and locked, `needed by Old Tower (Notes/Old Tower.md)`, as for a valid note, and Save stays open. While a repair blocks the package save, its reason (`Fix Notes/Broken.md first.`) sits on its own line below `Save selections` at every width, so the
first edit in the repair moves nothing.

Included automatically sits below packages in the left column. Show resolved requirements the DM has
not chosen directly. The name opens Lookup. Its menu lists the notes that need it and opens them in
Lookup. Show missing entries expands the existing repair list. Use the same folder labels as Library
to tell apart packages with the same name. Short package lists fit their rows. A package row shares one hover and selection
fill across the checkbox, name and menu. The checkbox changes inclusion, the name shows the
entries and the menu opens the package actions. Only a whole package has a full tick and
`All chosen · 2,065 entries`. Choosing every current entry by hand leaves a mixed box and
`6 of 6 chosen`. Count required entries separately (`5 of 6 chosen · 1 required`). Keep
those entries ticked and locked, even when a package has only required entries. Name the
campaign notes that use them. The page header puts `Open campaign entries` before the total
package count, which includes required entries. With edits pending, say how many package entries will be
available after saving. A wide entry list keeps the source path within two reading measures of the name. A package whose manifest
has a fault leads its count with the fault's icon in its tone (amber warning for a deleted manifest, red error for
one that cannot be read), as the About row does; the message above names the fault, and the row's accessible name
says it in words (`Manifest deleted · 5 of 6 chosen`). A package's heading shares the
centre line with its mode and the actions `Choose whole package` and `Clear whole package`.
These change the whole package, even with a filter. Show the matches and the total. Both
searches keep the same filter and accept arrow keys. Say `No entries match. Try fewer words.` for no matches.
Clicking an entry name, pressing Enter, Ctrl+click, middle click and the row menu open Lookup.
Press Space in the list or use the checkbox to change a choice. Leaving a whole package explains
that future additions are excluded and offers Undo for that package.
A partial package or a package with only required entries reports a mixed box. Its description
gives the count and the effect of a press. A press includes the whole package and its future
entries, even when the package is empty. A bulk action has Undo for that package until the
next edit to it, Save, Discard or reload.

For imported package changes, Select all and Clear all affect all eligible changes across pages.
Show how many ticks are on other pages. A change on hold shows its reason and links to the note
or sheet in Library when the check could identify a file. Back keeps the ticks.

A missing Campaign.md is a warning, as a missing manifest or folder is (R41). It states whether Splat holds the last read copy and counts its packages and rules. Writing
held text requires an explicit action. With no copy, `Write a new Campaign.md` sits beside the explanation
that the DM can write a new one with the default packages (`Campaign.md is missing, and Splat has no copy. You can
write a new one with the default packages.`). A missing or changed Campaign.md ends `Undo discard` of the package
choices: the discarded draft belonged to the file as it was.

### Packages

From Campaign, Add package focuses Package folder. From Library, Manage packages focuses Name.
Discard in New package keeps the name, parent folder and campaign choice for Undo until a new edit
to that section or a campaign switch. Registration keeps its own fields. Folder is one editable field with a suggestion menu, then
help. Typed words and the chosen value (`Main folder`) share one baseline, centred in the field. Suggestions include existing folders, use the combo arrow and normal text colour, and permit a new
subfolder on save. New packages default to the parent of the last registered package. New package has Browse
beside Folder and the full destination below it. Creating a package opens its first entry form.

A copied package folder names the original under Add folder and puts its ID in Technical details. Add folder
is blocked. The warning says the fact once; the kept line under Add folder says the next step, `Register it as a
new package to add it.`, and the same words are Add folder's hover and accessible description. `This folder is a
copy.` shows nowhere. Bordered `Register as a new package` sits on the warning's action
line, above Technical details. It asks for a name, writes independent package and entry identities, and has
one Undo for all files. Say `Registered “Ashen Reaches”, with no entries chosen for this campaign.`
or `Registered “Ashen Reaches”, with every entry chosen for this campaign.` When the DM changes
the selection or uses the copy in encounters, shorten the result to `Registered “Ashen Reaches”.`
and keep Undo. Start the use checkbox off when the original is in use.
Keep the warning above the `Register a copy` Label title and fields. The form has
inline creation's one order: the use checkbox and its help, then `New package name` with `Register` at the end of
its line, then the kept line with quiet Cancel at its start and the reason after it. `Register` keeps that one
word, so it never changes width. Like `Create package`, it is primary when the name is ready.
Cancel closes the form without writing
and keeps the name and the campaign choice for reopening. When the choice is off, help says the campaign keeps
the original and the copy is registered but not chosen. When on, it says every entry is used, including future
entries. Help under a field or section is `design::help`: `Small` muted words at `READER_MEASURE`. `Use the copy in encounters` keeps roster names, counts and changes, with one Undo. After registration,
quiet `Undo package registration` sits on the message line, as every Undo after a message does, and bordered
`Use the copy in encounters`, without an icon, sits on the next line: its border starts at the message words. The choice names what it changes, in its result's words: its result `Encounters now use the
copy.` keeps `Undo source change` on its
message line; after an outside change that Undo is blocked with its reason.

Unavailable packages keep their last known display name. Older unnamed selections say `A package that is no
longer on this computer`. Count affected campaign entries when references are known, with Remove from this
campaign and Find the folder… beside the message. Only Technical details shows IDs: on Campaign it is a link
among the message's choices, and while it is open the message's words end with `Package reference: <id>.`.
Removing an unavailable package has Undo and offers each affected encounter as a choice; the message's icon
centres on its first line. Unregister keeps the last folder in Settings. Library
says `Unregistered “<package>”. Its files stay in <folder>.` Check that the original folder
still holds the same package before restoring it. Library offers `Undo unregister <package>`
or the shorter `Undo unregister` when space is tight (M9). Keep the success result in the pane’s
message footer below the form so the scope, search and list stay in place. If Undo fails,
keep the result and Undo with the error. Campaign
offers Register it again.

Missing-package recovery searches beside known package folders. A unique match gets bordered secondary Use
this folder before Find the folder…; these repairs are bordered secondary. Remove from this campaign is a red
choice that loses something: it comes last (ruling R21), exactly `L` after the choice before it when it shares
their line, or on a line of its own `M` below them when it wraps. Each package fault is one typed message in the page's footer (`FaultMessage`), so the package
list keeps one place. Show one warning naming the old and new folders, `It was in <folder>/.`, and the
campaign notes that use its entries in its words (`Bridge Ambush and Shrine of Cinders use its entries.`); each
note is a safe choice of the message, `Open <name>`, which opens it in Lookup (a plain file is named only). A
note or a plain file uses an entry through a reference field, or a link or an embed that its reader shows (by
name, path, key or id); one function answers which notes use a package (`PackageSelection::campaign_users`, from
the campaign folder's index, `Folder::users`) for this message, the package list and the removal's warning. For a
package Splat cannot find, it answers from what the package held when the page last saw it; when it never saw
it, the words say Splat cannot tell which notes use it, never that none do. A note whose requirements Splat
cannot read, or a Splat note that does not parse, may use any entry: the words name its file (`Splat cannot
read what Ledger.md needs, so it may use them.`). A link leads where Lookup follows it (`content::links`): a
name that a campaign copy (the campaign's own, not a package's) shares with its original opens the copy, so it
is no use of the original. After `Remove from this
campaign`, the result says what was done first, a success with its Undo (`Ashen Marches removed from this
campaign.` with `Undo remove Ashen Marches`); the warning about the notes that still use its entries
follows it (`Bridge Ambush and Shrine of Cinders now use entries Splat cannot find.`), with one `Open <name>`
choice per note, four at a time. First, Previous, Next and Last move between groups of notes.
Use the file path to tell equal names apart in these actions, in dependency repairs and in the removal review.
Identify the campaign record by its file name and omit its Lookup action. Keep other issues and repairs visible.
Remove waits until the DM saves or discards pending package choices. A recovery's result names the folder (`Ashen Marches found in <folder>/.` with
`Undo recover <folder>`). The choices start at the warning text, below its words, in this order: the repairs
(Use this folder, Find the folder…), the `Open <name>` choices, Technical details, then Remove from this campaign.
A refused folder pick is the answer to the DM's last act, so it comes first in the footer, above the package
faults (ruling Q-x); it ends with the next act, when its package is found, or when the page loads again. Say Splat cannot find the
package only when there is no match. Use Body text throughout the missing-package sentence. The picker
starts beside the old folder and checks identity before restoring registration. A folder that holds another
package says the fault first and names both: `The folder <folder>/ holds a different package. Choose the folder
that holds Ashen Marches.` Both recovery paths have Undo. Each Undo belongs to its own result, with that
result's folder and registration: a later recovery of the same package, in any campaign, ends it.

A broken or deleted package manifest leaves its entries available and names the manifest fault. Campaign offers
bordered Open in Library first for unreadable manifests, then `Replace with a basic <file>`. Name the real file,
Package.md or Module.md. The replacement's consequence is in the message's words, after the fault; the actions
start at the warning text, below the words. While campaign changes wait, each write's choice is blocked with its
reason.
Campaign Packages and the Library details row say `The package manifest was deleted. Entries are still available.
Write it again, or restore it from a backup.` and offer `Write the manifest again` for a missing file. The old
file name is not stored. An existing file offers `Replace with a basic <file>` and warns that other fields
will be dropped. Keep the registered identity and reload. Writes show the success message `<file> was written
again.` and `Undo write <file>`, one verb for both, naming the file written, for a missing or a replaced file. The
message goes on to say what the file holds now and, for a replaced file, what Undo gives back: `It now has the
package’s name and ID in the current format. Undo puts your old text back.` On reload, if that file no longer holds the
written text, the message and its Undo go away.

### Rules and runs

This tab and [Link and folder](#link-and-folder) each use one scroll pane. Leave `S`
before the scroll bar. Put two equal columns side by side when each has at least `READER_MEASURE`
and the gap is `XXL`. Limit each to `FORM_WIDTH`. In less space stack the groups in the same
reading and Tab order.

Keep `Save run settings` fixed above the right edge of the scrolling fields. Group initiative and inspiration first,
then Difficulty and House rules in play. Under Difficulty, show `Using the campaign party`
or `No campaign party` above `Use a fallback party`. Let the DM edit the fallback even when
the campaign has a party. Keep the steppers visible and disabled when the switch is off. Keep the
last size and level, including unfinished input, when the DM switches the fallback off and on
before Save or Discard. While the fallback is on, both numbers must be valid to save. Show the
lock once above the fields. Put unread rule warnings above both columns and the reason that making
a house rule note is blocked beside its button. The saved fallback applies only without a campaign party.

### Link and folder

Start with the campaign name, its folder and `Edit details…`, followed by the D&D Beyond link
and Session folder. Put Technical details after both groups. Group Run, Encounter and Group folders in
the second column. Use the [Rules and runs layout](#rules-and-runs). A combat folder or rules
draft leaves the session folder, D&D Beyond link and campaign name open for editing. Switching
campaigns or changing the campaign's location waits for those drafts.

The first folder's field is `Session folder`. Give all four folders a Browse action that
fills the field and leaves the change pending. Missing run and session folders offer
`Edit run folder` and `Edit session folder` and focus the corresponding field. The D&D Beyond
picker follows the column width even when locked. Keep the four folder Save buttons equally wide
with centred words. Show status only for changes and problems. Folder help names its files and permits
a folder in an Obsidian vault. When offline, show `Not connected` with the offline icon and an
inline Settings link. Add `Showing the saved name.` when there is a saved link.
Once connected, fetch the campaign list when the picker first appears. Distinguish duplicate
names by DM or ID before selection. Refreshing the list keeps Undo for the saved link.

A change to the session folder also holds the campaign open. A missing folder alone does not.
Saving the folder waits for the DM to finish any open Session form with changes. It also waits
for the session note and template to save.

A session-folder change counts notes, events, templates and recordings left behind, and says what the safe
choice costs: `If you save without moving, Splat no longer shows these files.` Offer Move files and save
or Save without moving. The Link and folder pane is one block per value (ruling R24, `design::ValueBlock`):
its heading row, its field with its help, its save row, then the save row's own messages `S` below it.
Ctrl+S saves the focused details or folder form. A blocked form keeps the key.
Only the key owner can have a primary Save.
Edit details replaces the campaign folder block with the details form and brings it into view.
Show and save details here only for the open campaign. Ctrl+S leaves other campaigns' edits alone.
The encounter and group folders apply to new notes and copies. Keep existing notes in place.
The DM can correct either destination with an unsaved encounter or group open. Show Invalid
for a bad saved path and Not saved for a failed write. Keep the draft for another try.
Both must be inside the campaign and outside Campaign Package. Say so in each field’s help. The encounter folder help also reminds the DM to update path links after moving notes.
The heading rows have one
form (`HeadingRow`): the heading, its note (a state) on the same line, and its action at the right edge, one
control high. The session folder's warning, its save error and its move result are its block's messages (the
typed `Row` place), so the first typed letter, a refusal or a move never moves the save row or its field; they
may move the blocks below. The link's and the details form's messages stay in the pane's footer. While a run locks the page, show the available exit once above the first block.
Use `Pause the fight` during play and `Close the fight` in setup and results.
The switcher gives the same advice and offers `Back to fight`. On this page, each locked control keeps it on hover and in its
accessible description. Folder help
uses `design::help`. The save row's commit place holds
`Save session folder` in every state: while the current folder keeps files it waits, disabled with its reason, and Move files
and save and Save without moving are the warning's quiet choices under it, so a second press where Save was never
moves files. Refuse collisions and copy every owned file before changing the manifest. A run-folder
change counts saved files left behind. The run folder keeps the same commit rule (ruling M4): `Save run folder`
holds its place in every state; while the folder change leaves saved runs it waits, disabled with its reason
(`Choose below to move the runs or not.`), and Move runs and save and Save without moving are the folder warning's
two choices in the block's messages under it, offered only while no run and no encounter draft locks the folder. A choice's answer
(a failed move) shows in the frame after its press, as every footer press's does. The warning says the DM
cannot undo a folder move. Count unreadable files and other campaigns’ saves separately.
A duplicate ID blocks Move. Move runs and save checks the reviewed names and bytes again.
It copies only verified runs of this campaign without replacement, saves the settings,
then removes unchanged originals. If the system cannot confirm a copy or the settings, Splat keeps both
sets of files and shows the warning. Save without moving leaves files in the old folder. Block
run-settings saves while a run is open. Name Pause for a live fight and Close for Setup and ended fights. Folder changes name hidden unfinished runs and their states. A move
result gives counts and destination without another Saved label. A moved run has confirmation and `Undo move <fight>`
until the next note or plan edit.

## World

### Lists and searches

While the index loads, say `Loading notes…`. An empty World says `Choose a type or start with a plain note.`
and shows a single primary **New** menu and a **Canvases** button. Use **Dismiss** for a creation
error that has replaced the form. World starts in **Outline**. Its view tabs use `Segmented`.
Tab reaches the selected view. Left and Right switch views. Keep the open note when switching views.
Each view remembers its own search and filters. Outline and Storylines also remember their grouping.
**Places** nests entries under their current place. Align sibling names at every level.
Indent the arrow and name together. Keep the hover and selection fills the full width of the row.
The selection bar stays at the left edge. Brighten the arrow when the pointer is over its 24 px target.
Click the arrow to fold or expand the branch. Click `⋯` for the note’s menu.
Click anywhere else on the row to open the note.
Reserve the fold column for leaves too. A group heading folds across its whole width.
In the tree, Left collapses a branch or moves to the parent. Right expands a branch or moves to
its first child. Enter opens the note. The tree takes one Tab stop. Search keeps its own arrow keys.
Omit that column in the flat **No place** group after the tree.
Opening or closing a location or group keeps the list in place and the same note open.
Omit the **Places** heading when the tree stands alone. With other groups, count all notes in
the tree, including those under folded places. **Types** groups entries by kind or folder.
**Directory** shows summaries, types and immediate places in a wider list. **Only here** filters to
the selected place. **Include nested locations** includes its descendants. **Show all places** ends that filter.
Omit the Directory group heading. Show every group without a heading even if the DM folded it earlier.
Search gives the matching alias, file path or line of prose. Filtered **Places** also
names the immediate parent. In every grouping, Enter opens the best matching title or
alias. Exact names precede prefixes, whole words, partial words and prose. When two
files share the exact name, wait for the DM to choose a row. For a prose-only search,
keep the first excerpt active. For a valid, unused file name in an unfiltered search
with no matching title or alias, offer **Create “name”…**. Give that name its own draft.
Keep the search field and grouping controls in place when the clear button or filter chips appear.
Keep one line for chips and **Show in list**. Without chips, add `Outside these results`
when the open note is outside the list. A search starts at the check rows and keeps the
heading indent even while folding is off.
**Show in list** reveals the note. **Back** restores the earlier list.
While creating the first note, the empty list says `No world notes yet.`
When no note matches the search, say `No notes match. Try fewer words.` With filters alone,
say `No notes match. Clear the filters to see all notes.` Otherwise name the empty view.

A value row moves its action to the next line if the reader is narrow.

### Canvases

Use the card surface and a quiet edge to group its contents. Reserve the accent outline for
selection and keep the title with the words below it. Session and World use the same card.
Keep the height of the **Place** row fixed when a card is selected or used as
an arrow target. Show **Not set** until the DM selects a card with no place.

**Canvases** takes the space of both World columns. Keep the view tabs and
file warnings in the header. Put **New canvas** beside the canvas names and
**Add note** on the canvas. A note and its row both offer **Add to canvas**
in their menus. Name the destination. **Choose canvas…** offers another
board or a new one. Use the canvas menu to rename, reload or remove a
board. Keep unfinished labels through a rename. Removing a board leaves
the World notes in place and offers Undo. If that canvas already has the note,
reveal its card. If no canvas exists, show the note’s name while asking
for the new canvas name. Keep the World list’s position, search and open
note when the DM goes to a canvas.

Share the board, card selection, position, edits, drafts and Undo with the
Session **Canvas** panel. When switching pages, scroll just enough to show the
selected card. Show **Insert link** only beside the session draft. The canvas works before
the first session.

In World, Ctrl+N on a canvas opens **Add note**. With no board, it opens
**New canvas**. Focus **Add note** after making an empty canvas.
In both World and Session, **Add note** becomes **Cancel**. Focus search
inside a temporary card where the new note will go. Keep the board at its
current size and scroll position, even when it has no cards. Fit the picker
inside the visible canvas and clear of its scroll bars. Use the accent outline
only when the picker occupies the new card’s position. If the destination
is off screen, keep search in the upper right until the DM chooses a note.
Keep the results scrolling inside the card. Put active filters in its
Filter menu so they leave room for matches. Preselect only a unique best
name or alias. For tied names or a match in prose alone, let the DM choose
a row before Enter can place a card. Keep an interrupted search with its
board, including the chosen Place, until the DM resumes it, places a card or cancels. Keep filters
after placing a card so **Add note** can find the next match. Cancel
clears the search and its filters.

Use **Find or create a note** for Add. In an empty campaign, invite the DM
to type a name. Keep commands for a selected card out of search. When
the selection leaves the screen, name it beside its actions.
Mark matches already **On canvas**. Choosing one brings its card forward
and keeps the last Undo. **Reconnect** always acts on the broken card.
When a moved file has a unique matching note ID, suggest its current name
in **Reconnect**. Wait for the DM to choose a file before changing the card.
Give search and **Overview** temporary scroll positions so leaving them
can restore the reading view.

Show a note’s type on its card and before its path in search results.
With a title in **Add note**, offer **Create note** for a plain note and
**Create by type** for the built-in World types. Use the same choices and
descriptions as the note editor. Let the DM choose a place for a typed note.
Block only the choices whose files are
already taken. **Another type…** searches the campaign’s own types and
accepts a new one. Keep filtered searches and **Reconnect**
free of creation actions. Start a new NPC above its built-in headings so
its first paragraph is the summary. Start other types and campaign templates
at the first empty heading. A World event leaves the play Timeline unchanged.

Undo on an added card keeps the note. Undo on a newly created note
also removes its original, unchanged card. Another placement or an edited
board can still use the note. Name that board and ask the DM to remove
the card first. When World renames a note, update matching file references
on every canvas. Undo restores each unchanged canvas with its exact bytes.

Show complete lines of prose and an ellipsis when more follows. Offer
an unset Place beside the note type without moving the prose. A click
in the preview opens the editor at those words. Enter on a title returns to
that card’s saved caret, or the start of the note on the first visit.

Drag a card’s title to move the whole card and its arrows. Keep the point
where the DM pressed under the pointer. Save one move on release over the
canvas. Hide the title hint during the drag and after release until the
pointer leaves the title. Escape or a release outside the canvas cancels the move.
On a title, arrows move the card and Ctrl+Alt+arrows go to a neighbour.
Holding an arrow previews the move. Release it to save the whole move
as one action, or press Escape to cancel.
Press A to choose an arrow target by name. Keep the board still while
choosing a target and typing the label. Float the form next to the target,
or near the source if the target is off screen. Keep the form inside the board.
Check the visible board on return and while it stays open. If a parked label
differs from a new version on disk, show both and ask which to use.
Offer **Discard draft** with Undo for a missing arrow or removed canvas name.
A proposed name returns with its board on Undo. A new board starts fresh.

Right-click a card or press Shift+F10 or Menu on its title. **Copy note**
copies the full Markdown behind the preview, including unsaved edits.
**Copy note file** puts the saved Markdown file on the clipboard.
**Copy note link** copies the link to this file. **Remove from canvas**
removes the card and its arrows and keeps the World note. Delete on the
card title does the same. After removal, focus the nearest remaining card
or **Add note**. Undo restores the card and arrows together.
The editor keeps its own text menu and uses Delete for text.

Drag empty space to pan. Double-click it to start **Add note** at that
point. Keep that point even if the picker must move to fit.
Double-click another point to move the destination without retyping the name.
Use it only for this search and only for a new placement.
**Overview** fits the card layout and arrows to
the available space, down to a quarter scale. Keep the text at a readable
size. Give the title up to three lines before adding the note type. On
larger boards, keep panning and **Cards** available. Hover or focus a
card to read its outgoing labels. Edit a label at its arrow. Name both
ends and the board for a parked label, even if one end is missing.
Keep the text available for copying. Selecting a card here,
choosing it in **Cards** or following an arrow label returns to the title
at reading size. Back and Forward retrace these jumps, including the initial
view with no selected card. Follow a renamed board and skip removed cards.
A click to select a card
leaves history alone. **Open in World** opens that exact file in the World
reader. Back returns to the card.

### Storylines

**Storylines** opens a **Journal** grouped by party status. **Reminders** lists the people and
places with reminders. The story, its linked note and the current scene all offer **Log outcome…**.
Include the story, target and prompt in the accessible name and in **More reminders**. If the link
matches no note or several, explain how to fix it beside the prompt. The DM can still log the
outcome from the story. Only a link to one note gives a reminder in play.
**Linked notes** in Connections lists the World notes named in the story, once each. In
**From other notes**, skip reminders already visible in the reader. Keep other mentions.
On a story, put **Log outcome…** beside **Add to Log**. Show the story name once above its
choices, then the target, prompt and any link warning. Keep each reminder in the editable text.
While a composer is open, **Resume Log** returns to it. Reopening the same reminder keeps
its draft and the note that started the action. On a linked note, keep up to three reminders visible even
while the Log field is open. Show one in a live scene. **More reminders** and **Next**
reach the rest. Keep the selected prompt while it remains in this scene, including after
an edit elsewhere in the session. Keep **Next** at the start of the live row so a longer reminder cannot move it.
**Log and clear** saves the DM's account and removes only the selected reminder.
If that exact reminder moved, ask before clearing it. Keep changed or repeated reminders intact.
Return to the note that started the action. Name both changes in the result. **Undo log and clear** restores both. Changing the party's
status leaves reminders alone.
While a new storyline still has its empty starter sections, explain what belongs under
Party plan, Waiting for, Reminders and Log. Keep the hint out of the saved note.
The DM writes each reminder as a single bullet under `## Reminders`, for example
`- [[Court]]: Ask about the seal.` Keep these private prompts separate from the party's status.
An unfinished outcome keeps its original reminder through a restart. Saving it checks that
the reminder still matches and keeps its block ID on the Log entry.
Under **Open threads**, a story without a task offers to add a link to the session in play.

When editing a session, **Make storyline…** in the scene outline takes the unchecked task at
the cursor. The DM gives the story a title. The story starts with the task’s words. Keep
links to the original passages when copying them. Append a link to the story after the
task’s words. Keep the original links, checkbox and any block ID. Omit the final block ID
when showing the thread. Resolve each reminder and scene link from the note that contains it.

### Passages in World and Lookup

Offer **Sections** beside the title actions for an editable note. Show the word count,
the search matches by heading and line when a search is active, and the draft’s headings.
Use the source range of the chosen excerpt for search, Questions and Connections.
**Open in World** keeps the passage that Lookup opened. Reveal folded text and briefly
mark the destination. Place a caret without selecting words. If the source changed,
tell the DM that the passage changed. Identify a missing heading or block by name.

### Connections

Show **Connections** only when the note has some. Put short lists below the note.
For longer lists or open threads, put the column beside the note when both fit.
Put **Hide** beside the Connections heading and **Show connections** on the note.
Give taller windows more rows. Each long section has its own Previous and Next controls
followed by its range, such as `25–48 of 82`. Paging Here leaves Residents and the other
sections in place. World remembers each section’s first row with the visit. On resize or
a change to the list, show the page that holds that row or the last page if the list shrank.
Omit repeated kind labels in a uniform list. Keep summaries and locations. Use the extra width of larger windows for the list,
the editor and Connections. Keep the two reading panes close together. Here, Residents, Members,
History and From other notes have separate sources. Recent play links to the session or Log that
holds each line. When a session note saves, update that file's index entry and refresh its
excerpts in World and Lookup. Keep the open entry and scroll position. While an index update
waits or runs, show `Recent play · Updating…` above the previous excerpts.
Under **From other notes**, group excerpts with a link to this note under **Backlinks**
and plain references under **Mentions**. One source can appear in both. Offer **Link mention**
on an editable source. Show the first three excerpts per source with an action to see all
of them. Page long lists. Opening an excerpt goes to that occurrence in the source.

Show open threads from the session in play beside Recent play in both readers. Link to
the source session. World offers completion and addition. Each has one Undo on
that session, available on each linked entry until the session note changes.

Window history restores the World note or list of questions with its search and filters.
Opening a different note after Back clears Forward.

### Questions and drafts

**Questions** and **Things to check** are rows above the notes. Questions counts open
and resolved tasks separately. Filter by question or source. Page by source note, show
the range of notes and use spare width for their summaries. Each task has a checkbox and a link to its source. **Answer…**
opens the answer field. Saving adds the decision and ticks the task. A checked box in **Resolved** reopens that task.
Each change has Undo. Keep a note’s own questions out of Connections. Above the note text,
put **Answer questions (N)** in a closed quiet section. Open it to show up to eight questions
with the same words, checkboxes and **Answer…** actions as the list. Offer **All questions**
when more remain or an answer is in progress. Leaving an untouched answer frees the field.
Keep a separate draft for each question. In a note, expand the field below the question.
**Back to note**, **All questions** or Escape returns to the note or list and keeps the draft.
Offer **Resume…** on that question. Above the list, show the source, question and
**Resume answer**. Page through unfinished answers there, even if the source changed
or disappeared. In filtered or resolved results, show the count and a link to all unfinished
answers. A source checkbox resumes a pending answer. If the task moved, confirm its new
position before saving. Only saving the answer ticks a question with a draft. The DM can still
tick or answer other questions.
Enter and Ctrl+S in an answer or thread field save that field. **Save answer** or its
shortcut returns to the originating note or list after a successful save.
**Add to Log** accepts the DM's own account of a discovery and links it to the session in play.
In World, show a place picker for each new typed note and generated NPC. Offer **Clear place**
when a place is set. Use the Directory scope first, then the current note’s place. For a missing
link, use only its source. A held NPC keeps its choice. A plain note has no suggestion.
Show the file and template before creation. Offer **Open existing note** for a path in use.
Each kind of new note keeps its own draft, even when only Type has been filled in.
Opening a note or pressing Escape hides the form and keeps its fields. **Discard draft**
offers **Undo**. An empty form has **Cancel**. A link in **Notes to write** opens its
own draft and offers **Continue** for another unfinished note, including its type.
An unfinished thread stays with the entry and the session in play when it was started.
When that session is out of play, show the draft with the session name and **Copy thread**
on the entry. Escape or Cancel closes an untouched thread. Escape keeps any words the DM entered.
For any thread or unfinished answer, **Discard** removes that draft and offers **Undo**.
Keep each result with its question or its note and session. Discard changes no other draft or campaign note.

Show **New** once, in the empty state or in the header. Its menu lists `Note…`, `NPC…`,
`Location…`, `Organization…`, `Event…`, `Storyline…` and `Generate NPC`. The ellipsis marks a choice that asks for a name.
Generate NPC makes its card at once. Reuse a name offered by **Create** in **New**.
Keep any other unfinished form.
The optional Type field accepts text and offers the same types as **Create by type**.
Use **Organization** for a guild. Keep a campaign’s own `faction` type available.
For a quest, choose **Storyline** under **Type** to keep the name already entered.
Use **New** → **Storyline** to start a fresh one.

Keep the source editor open while a linked note is created. Read the written paths
after creation, rename and restore. Refresh searches, pickers, missing links and
connections together. A name used on many pages can require a new pass over the
connections in memory. Read the catalogue again when the change affects ownership,
duplicate identities, session labels or dependencies that the catalogue resolves.

### Note reader

Readers offer the relative path, **Edit in Obsidian** and **Show file** for every text note.
For an editable typed World note, put these in the title menu to keep the prose near
the title. Keep the file line visible for duplicate names, warnings and repairs. Its path
shortens from the front and keeps its file name whole; when `…/<file name>` does not fit beside the links, the path
takes its own Read row and the links the row below, as in Library. Duplicate readers keep
the path on this file line only; search results keep paths to distinguish names. A duplicate Lookup row
puts the path right after the name, so the part that differs is cut last. Plain notes use
one-line rows. A plain note's `Give this note a type` section says what a type gives the DM, and does not repeat the heading:
`A type adds the fields for that kind of note, such as an NPC's place and stat block. Its text stays the same.` How Splat stores the type waits in Technical details at the end of the section. Help
under a field or section (`design::help`) wraps at the reader measure. A plain note's properties (its front matter,
which Splat does not write) wait in a closed `Properties` quiet section above its text, one fact line each
(`kit::fact::fact_line`). Its open state is the note's. The reader formats values only when the section opens.
The index reuses the parse while the note's front matter stays the same. Properties that do not parse are a warning line that names
the line, and the note's text still shows. Help
text states the purpose in the DM's words; file formats and field names go to Technical details. Typed names that match show each filename on the second line. Copied typed notes remain
visible with duplicate warnings. A duplicate NPC still has its existing name-only roster override; its
warning does not imply changed stats. Encounter repair opens World for World notes. An empty editable note shows the editor hint.
An empty read-only note shows `Nothing written yet.` The file line keeps the one `Edit in Obsidian` link.
A History list gives its dates one column, as wide as the widest date in the list plus an `S` gap, so event
names share one left edge and a wrapped summary stays right of the dates. The column takes at most a third of
the width; a longer date wraps in it, with its first line on the name's line. A row without a date keeps the
column empty. A row in Here, Members or History is one paragraph: the name's link, then what the note is, wrapping at
the name's edge with one `Small` line pitch; the link keeps its 24 px target on the first line, with that room above and
below the paragraph. Lookup's `Use your own names` never replaces an unsaved NPC on the World page. World opens on its own card,
which says `<Lookup’s NPC> is not saved. It is in Lookup. Save or discard <this card’s NPC> to show <Lookup’s NPC> here.`
while Lookup holds that NPC, so each of the two NPCs has its name. It is a state, so it is an info `small_message` with
its icon and bar.
Keep Previous and Next in the same places while paging through Connections, Questions
or Things to check. Each section of Things to check has its own controls. In Notes to write,
the missing name comes before **New note…**. Show the source sentence and **Repair in**
with the file path. Include Session notes. Page through the files when several notes link
to the same missing name. Open the link picker in the selected source. Under **Nothing points here**, explain that
the notes have no links, place or group. When two notes have the same name, show the
shortest distinct folder beside it in the checks and the header menu. Use the full path
if the folder alone does not identify the note.
Block Previous on the first page and Next on the last. Keep the range after both buttons
so a change in digit count cannot move either target. A single page needs no buttons.

The DM can edit the name, look, manner and want on a generated NPC card. Show a name conflict
by Name and the destination by Save. A conflict blocks Save NPC. Save the short summary without
empty starter headings. Keep any campaign template. Keep Discard, Save NPC and Reroll all
in that order, with Undo reroll after them.
Use `kit::npc_card` for the fields, destination, actions and held row. World lists table
sources below the actions. In Lookup, keep the path and actions just under the details.
When the details are long, scroll the fields and sources together above the actions. The note
editor keeps the card beside the command. A table warning names its source in the message
and the accessible name of **Open note**.
New and Save NPC put the caret in the new note's text in the reader that made it. Enter in any
card field or Ctrl+S on the card saves the NPC. New and Save NPC leave a creation result
and Undo in the note’s footer. Each note keeps its
own Undo for this session while its file stays as Splat made it. When the full label will not fit, show
`Undo`. Keep the full label in the hint and accessible name.

### Files and repairs

A writable World note’s row and title menus offer **Copy link**, **Open in Lookup**,
`Rename…` (F2) and `Delete note` (Delete).
Rename selects the current name in a dialog and shows the destination in the same folder.
Escape or `Keep draft` keeps a changed name for the next F2 on that note, even after a restart.
Mark the row while a name is pending. Show a refusal beside the field and keep the dialog
open for correction. **Discard draft** offers Undo for this name.
**Rename and keep alias** also saves the old name as an alias. Enter in the field
still uses **Rename**. The new name, the matching title, the file move, the alias,
links and matching file cards on every canvas share one Undo in the reader.
Keep each card’s position, arrows and other data. Leave a card alone when it has
another note’s ID. Name each file that changed during the check or before Undo.
If a property or Timeline event uses the name as plain text, name the file and keep the note in place.
If several links could not change, show the first file and the number left. Offer `Copy file list`
for all the paths and reasons. A saved name draft blocks removal, Undo create and Undo rename
on its note until the DM finishes or discards the name.
If the stored name and file name already differ, resolve the warning below the file line first.
Delete checks the same links and drafts as Undo create. For several linking files, show
the count, first path and **Copy file list**. Offer direct links to identifiable sources. On deletion, open the next listed note or
the previous one if the deleted note was last. Keep a result per campaign and deleted
note, including the last note in an empty World. The footer names the note and file and offers
Undo, with `Older` and `Newer` when there are several deletions. Undo restores the original
bytes only while the path is free and the note’s ID has not reappeared.

The count of unreadable notes opens a single file directly or a menu of their paths.
Keep the search. The repair editor uses the height left by its file name, actions and
diagnostic. **Close note** leaves the repair without losing a draft.

During Undo, say `Checking notes for links.` Keep the file if it changed or moved, another file has the
same ID, a note links to it or a draft needs it. Say why it stays. Undo of Save NPC brings the card
back where the DM saved it, with its name, attributes and suggested place. Keep a newer card or its
Undo discard in that place instead.

An unsaved generated NPC on the World page is a held draft. Only Save NPC and Discard end it. Every other path keeps
it: Things to check, Open questions, another note, a repair, New, a reveal from another page and Lookup's link. While another
view is open, put the draft icon and `Unsaved NPC` in the unsaved colour first, then the name
and `Show`. A rule separates the row from the view below it. On the card, a failed save hides
the `Will save` preview. Keep the error across rerolls while the proposed path stays the same.
Show, Generate NPC and Lookup's link reopen the card. If Generate NPC finds a draft,
tell the DM to save or discard it before generating another. World, Lookup and a note editor's
`/` command draw the same fields with `kit::npc_card::npc_parts`. Put each Reroll beside
its caption. Let traits wrap across the field. Show two to four lines, then scroll.
After a single Reroll or Reroll all, `Undo reroll` restores the previous card, including any
custom wording, table sources and warnings. Another edit, successful roll or ending the card ends that Undo.
Keep the whole card and its Undo through Show, searches, Trackers, closing Lookup and opening names help in World.
Discard leaves an Undo in the World footer or Lookup panel. It restores the whole NPC
through visits to other notes and views until a new roll, a campaign change or the end
of the session. A held NPC blocks a campaign switch and returns after a restart.
The rail shows `Unsaved NPC` with the draft icon while the NPC is held;
it is a link that opens the NPC's card on World from any page. An NPC that Lookup holds (generated there, not saved) is
named in the rail the same way, also while Lookup is closed; its link opens Lookup, which shows the NPC's card or its
`✎ Unsaved NPC <name> · Show` row.

Every World result with an Undo (a value, name, edit, identity or file change, and a discarded edit draft) and every
reloaded field draft with its `Undo reload` belong to the campaign and note that made them. Lookup keeps its reader across a campaign change, and the result shows, and its Undo acts,
only in that campaign. A note's result is that note's own (one per note): an action on another note, opening another note or
another page leaves it, and the next action on the note, a change of its file or the end of the session ends it. Its owner is
`world::NoteOwner` (the campaign, the note's id and its path), made by one function from the item on screen
(`NoteOwner::of`); a package entry has none, and a note with the same path but another id is another owner. The results
are kept by owner (`world::kept::Kept`): the footer asks for the open note's owner, and a draft or text let go is found
through its campaign's index, so a draw reads no other result. A new load of a campaign's notes reads the files of that
campaign's results only; another campaign's results wait, unchanged, until their campaign is read again. A file rename's
result ends when its file no longer holds the note and the bytes the rename left. A discarded edit draft is its note's:
a change to another note leaves it. The footer shows the
open note's result only, so it holds at most one per note, besides an identity repair's and a draft let go. Every World and Lookup result, and the error of the last action, sits in one place: the pane's message footer (Widgets,
Message footer), pinned below the reader, so the title, the file line, the value rows, `Add to fight` and the prose
never move when a result comes or goes (round 26). That holds for `<file> is now a separate note.`, `Note repaired.`,
`<name> draft discarded.`, a recovered draft's save result (`Changes saved.` with `Undo changes`, or `Your changes are
already in the note.`), a name or file rename, and every value change. During draft review and with no note open, the
result is in the same footer. A later result on the same note replaces `Note repaired.`. Results with a live Undo come
first, then the error. An older Undo whose file a newer result wrote refuses and leaves the bytes; the newer Undo goes
first. The note's own faults (unread values, a place loop, a duplicate's repair) are the note's state, not
results: they stay below the file line. A draft whose note is gone is no note's state: its warning, with `Copy text`
and `Discard draft`, and then its `<name> draft discarded.` with `Undo discard of <name>`, sit in the pane's footer of the
campaign that owns the draft, whatever note is open, including during draft review.
A finished change has the success tone. Show `Saved “<name>” in <path>.` for an edited note, a value change
(`Stat block set to Guard.`, `Place set to North Gate. It was Watch House.`, `Place cleared. It was Ashfall Keep.`: the
row's label, the result and its Undo, `Undo change to Place`, say one name, `Place`, as Status and Part of do; a Log
line says it too), `Name changed to <name>.`, `Note repaired.` and
`<file> is now a separate note.` (`world::CHANGED`). Encounters' finished changes have it too: a replacement
(`Replaced Unknown creature with Ember Cultist.`, `2 Cinder Wolf rows replaced with Guard.`), a removed member or
group, a group moved or deleted on save, a removed encounter (`Removed encounter <name>.`), and a deleted run. A result that wrote nothing keeps the info tone:
`Your changes are already in the note.` and `<name> draft discarded.`. The unread `Part of` warning is a body fault
(`BodyFault`). In a reader without a file line, put the bordered `Edit in Obsidian` button at the
warning's text edge.

In World and Lookup, `Reader::value_rows` supplies the same inline fields in the same order.
Show the values the note has, with a visible `Change` action beside each. Keep the label,
value and action level. Edit a populated field in its own row. Use **Disposition** for
the visible label and **Disposition toward party** for the action and field name.
For Relationships, enter a role and use **Link a note** to choose a target by name
and path. Keep direct entry of roles and links. A storyline calls its field `Party status` and keeps its menu of stages.
Below the set values, keep the common actions on a wrapping line of quiet plus
buttons. Put the other unset fields in **Add field** on that line. Hide the menu
when it has no choices. A note's type determines which fields to offer. Keep
values the DM supplied on other types. Use the inline editor for words, the
three visibility choices for Visibility and a searchable note picker for links.
Offer Remove for each link in a list. **Create by type** keeps the proposed name, type and
place with this field on this note, separately in World and Lookup. **Hide**, Escape
and a detour keep the proposal. **Resume** opens it again, even after a restart. **Discard draft**
offers Undo. Only **Create and link** writes the proposal.
Render the campaign image at its field
and name the field Portrait, Map or Emblem on an NPC, location or organization.
Show links from other entries under Relationships with the role and a link back
to the entry that owns the fact. Page these links like other related notes.
Offer Stat block on NPCs and Home base on NPCs and organizations. Events start with
empty When and Until fields. Offer both even when the file omits them. Save these
dates like Status. Keep existing dates, stat blocks and home bases on other types.
Only an entry with a nonblank When appears in History.
Offer Place, Group and Status where they apply. Each action has one Tab stop and an
accessible name such as `Change Home base`. Both readers offer the same file commands.
Show Status once. Where there is no row, a package or built-in entry keeps it on the kind line.
Use `Body` for values and `Small` for prompts. Keep the label column and a 32 px row pitch.

Keep a link and its `Change` action separate so the DM can follow the link or change the value.
Place `Change` one `L` after the widest value, up to the value measure. Wrap values inside the
column with `Change` level with the first line. Keep `not read` in the warning colour. In a compact
reader, name a duplicate's file in the kind line while its repair message shows.
Missing links retain names and keep `Not found` on one line beside a label column. A missing link's icon and name
are in `Body` in the warning tone, as large as a set link; only ` · Not found` is `Small`. In a narrow pane (Lookup beside World), each label stands
above its value with an `S` gap above the label. The value then keeps the label column's room, and only Change and its
`L` gap come off its width; there a missing link's name keeps its line, wrapping by whole words only when it must, and
`Not found` has its own line directly below it. The value column measures each value as it is drawn, including a
missing group's icon and ` · Not found`, and each wrapped line of Part of apart: Change follows the widest drawn line,
and a group is measured by the name its link shows, not the words in the file. Empty or whitespace-only place, stat block and group values, and a Part of key with no value, are unset and give no warning. Broken links have a
warning icon, list warning and count in the header. A Part of target that is not found is a broken link
(`Group not found`); the header counts its note once, and the count's menu opens it. A place link that
matches more than one note also needs fixing: its list row says `Place has 2 matches`, and the header
count and its menu include the note until `Always use this one` picks one. A note whose file name is not its name
(`The file is Mara Vell.md, but the name is Rook Ambry.`) says `File name differs` on its list row (the fault, which fits a narrow list whole; the reader's warning names both names and offers the two renames; while another note has the same name, its own file follows, `File name differs · Mara Vell.md`, as a same-name row's file name tells the rows apart, and where those words do not fit the row whole, the row keeps the file alone after the warning mark, `⚠ Mara Vell.md`), and the header
count and its menu include it. A note whose `Place` chain leads back to it is in a place loop: each note in the
loop says `Place loop` on its list row, the header count and its menu include it, and its reader says
`Loop One is in Loop Two, and Loop Two is in Loop One. Change one of them.` A row with more than one link
problem says `2 broken links` only when every target is missing; when one of them waits for a choice or is in
a loop, it says `2 links need fixing`. Table faults use the
same list warning and header repair link. Unread values name field, bad value, source line and repair, in
the form `Line N: <Field> "<text on that line>" was not read. <How to write it>.` In World and Lookup, a value
longer than 40 characters is quoted by its first and last 12 characters with `…` between
(`"{id: 32f6c87…the lost]]'}"`); the line number says where to look, and the warning's hover and accessible
description keep the whole sentence. A line warning's sentence
starts with `Line N:` and is made with the warning; no screen adds the line, so a run saved by an older Splat shows
its warnings in the words it saved. When the shape is not
obvious, the repair gives an example: Hit Points says `Start with a number, such as 22 (4d8 + 4).` Every unread-value warning
sits in one place: below the file line, above the value rows. It wraps at the reader measure. Every other World warning sits below the file
line too and wraps at the reader measure: a draft whose note is gone, and a place loop. The file line and its links
keep their place when a warning comes or goes. Folder groups use normal-case paths after
type groups, each with `/` after it (`Places/`); notes directly in the campaign folder are the group `Campaign folder`, with
no `/`, as no folder of that name exists. `folder_group_heading` takes a `FolderGroup`, built only by `FolderGroup::of_path` (a
path relative to the campaign folder; `/` at its ends and `./` before it are dropped, and empty or `.` is the root), so
the root's name is decided in one place. A real folder named `Campaign folder` shows as `Campaign folder/`. The empty Status field shows the faint placeholder `E.g. alive`

Change pickers focus search. Rank titles and aliases as in World. Show a matched
alias beside the note’s name. Include the type and file for names that tie. Enter
accepts only a clear name. Let the DM choose with the arrows or a click when names
tie. Show an exact match that cannot be assigned, such as a plain note, as
unavailable and hide Create for that name.
Place choices start at the value column beside Place, in World and in Lookup, with one file link and a
bordered `Always use this one` action on each row; the link centres on the action's line. Change and the choice actions share one column: the
widest value or file link in the block plus an `L` gap. A saved choice changes only its key and has Undo,
which checks the file before writing. Always use this one saves a path with Undo. Change messages are
sentences that name both values as the rows show them: the name of the note a link opens, else the words in the file
(`Place cleared. It was Ashfall Keep.`, not the alias written in the file). Only the note's Log lines keep the arrow form
(`Place Ashfall Keep → not set.`; a Log line written before round 29 says `In`, and still reads). When another World note has the same name, a result and a picker name the folder too
(`Place set to Watch House (Locations). It was Watch House.`), so the DM can tell which file the change chose. They sit in the pane's footer, as every World result does. Clearing a value restores the empty row's action. A place that matches more than one
note is the link `⚠ <name> · N matches`: the warning icon is its own glyph in the warning colour before the link
words, so the underline covers only the words, as in `status_link`. Its accessible name keeps the icon. Different file and
stored names offer two safe repairs under the warning's words, one per line (ruling M23: round 24's two choices `L`
apart on one line give way to the typed repairs): `Rename the note to <file name>`, with a
guarded update and `Undo name change`, then `Rename the file to <name>.md`, which keeps the name the DM typed. The file
move never replaces a file, not even one that arrives during the move, and checks that the note still holds the text the
reader came from: the whole file the index read, byte order mark, line ends and comments included. Where the folder's
file system offers no move that refuses an existing file, a hard link and the removal of the old name move it; if the
old name cannot be removed, the new one goes again and nothing moved; if neither can, the message names both files and
says to delete the new one by hand. Where the file system offers neither move, the choice says `Splat cannot rename
files safely in this folder, so nothing was moved.`; its result `The file is now
<name>.md.` has `Undo file rename`, which checks the same before it moves the file back, and only in the campaign that made the move. The file choice is left out
while the note has a field draft for review, or when the name cannot be a file name.
In every World creation form, put the file path or the
reason Create is blocked below the fields. Place Create on the next line, after `Cancel` on an
empty form or `Discard draft` when the DM has entered a name or type. Discard closes the
form and leaves Undo in the World footer. Escape keeps the draft for this kind of note.
Reopening the same kind restores its name, type and suggested place, including after a restart.
Each missing link can open its own note draft. Show `Continue “<name>”` for the other drafts.
Editing or discarding one note draft keeps the others and their Undo.
Lookup's NPC reader shows World's value rows.
A missing link there reads as its other values: the muted label, then `⚠ <name>` in the warning tone on Change's line,
with `Not found` on its own line directly below it, as in every narrow reader (`Place` `⚠ Watch House`, then
`Not found`). Round 24's one-line form for Lookup is replaced: with Change on the row it cut Change.

With no run open, the title line of a creature or NPC in World and Lookup has a quiet `Start fight`
with the run icon, below the kind line, named `Start a fight with <name>` and
blocked as the encounter editor's `Start fight` is. While the encounter editor is the page, Lookup's reader has
no `Start fight`: the editor's own primary `Start fight` is the one there. While a run is open, a creature's or an NPC's reader has a
quiet `Add to fight` action with the plus icon. Name it `Add <name> to the fight`.
With a known stat block, one press adds one enemy and rolls initiative. An NPC joins under its own
name. The run header offers `Undo: add <name>`.
If the run refuses, give the reason in the reader’s footer. Link an NPC already in the fight to its
row. Omit the action during draft review.
For an NPC without a stat block, use `Add to fight…`. Open a form under the reader’s values
for the stat block, side and initiative. The DM can also save the stat block to a campaign
note. Leave a package note unchanged. Hide the title action until the form closes.
Check that the action still applies to the displayed NPC and stat block before adding it.
Use the shared stat block picker and show the chosen source. Enter in
Initiative submits the form. If the stat block cannot be saved, keep the form open. Show how
to join without saving it. If the run refuses the addition, keep the form and show the reason in
the reader. A stat block already saved to the note keeps its own Undo. Retry adds to the fight
without saving that link again. Open Run only when the form succeeds. A campaign World entry also has a quiet **Add to Log** with its icon.
Group the actions on a row below the kind line, starting at the text edge. Wrap whole actions,
keeping each icon and label together. Keep the unsaved mark after the title.
**Start fight** saves `Fight with <name>` with the party and the creature and starts its run; an encounter of that name (or of
that name with a number) that was never run and holds the same roster starts instead. An NPC with no stat block
opens the run's made-up form in Arrivals, with the name filled in and the keyboard in HP. `Add to Log` opens one
`add_field` under the kind line, named `Log line for <name>`, with the placeholder
`Who heard what, and from whom?` or, for a Storyline reminder, `What happened?` and the
keyboard in it; the line's stamp (`Session 12, Day 3:`, the stamp of a Change at that moment, or the day alone
when no session is being played) stands before it in `Type::Small` `muted`, on the field's line while the field
keeps 224 px (the field's width as the form gives it back) and the words it holds fit whole, else above it, so a done scene's long words are never cut. Stamp and field end at the reader's measure
(`READER_MEASURE`, 488 px), as its rules do. Enter or `Add` adds one line at the end of the entry's `## Log`
(Splat makes the heading when the note has none) and closes the field. For a reminder, `Log and clear`
also clears that reminder. Escape or `Cancel` closes an empty field. With words in the field, Escape
returns the keyboard to the window and keeps the draft with its source. A second Escape can close Lookup.
An empty line stays open on Enter. Keep Cancel or Discard before Add.
`Discard` keeps the whole Log draft, including its source and return note, for Undo in this reader.
The result of a regular addition, `Added to <name>’s Log.`
with `Undo Log line`, sits in the pane's message footer, as every World and Lookup result does; Undo removes
that line only while the file holds what the act wrote, and ends when the entry's text changes or the reader
shows another entry. A failed read or write is the error of the last action, also in the footer: it names the
file, and the field keeps its words. Keep the words with their campaign and entry. From the first words, keep the displayed
session and day, even if either is absent. Follow a renamed session by ID, including
after Undo of a discard. When the current stamp changes, offer it explicitly for a
manual line or reminder outcome. If both are now absent, offer `Remove session and day`.
A scene keeps its source session. If a different Log request arrives while the field holds
words, show both prompts and stamps. Offer **Resume draft** or **Start new line** before
Enter can submit either one. **Next Log draft** returns to a parked line for this note.
Drafts wait across note and campaign changes. The campaign switch's guard counts them. A restart restores the line for the DM to add.
When the entry is gone
(deleted, or another note took its ID), its draft waits for nothing, and the pane's footer says
`“<name>” was deleted. The Log line was not added: “<words>”` with `Copy Log text` and `Dismiss`.
Copy shows `Copied` for two seconds and leaves the words available until the DM dismisses them.
This also applies while Lookup shows no entry. A package's entry has no `Add to Log`.

In both readers, `Change` opens a `kit::Picker` directly below the value. The search takes the keyboard.
Use the indexed World lists (`ContentIndex::world_lists`). Place and Home base list locations first.
Stat block lists creatures. Part of omits this note and its existing groups. `Clear value` comes first in an empty search. When creation is available, show matches, then Clear and Create.
Part of also has `Remove <group>` and `Cancel` below the picker. Escape clears the words first
and closes an empty search. Keep
those group actions until Cancel. Other pickers give the keyboard back to the row that opened them.
Selecting an entry commits the field. A search alone makes no file. Show the destination
beside Create. Offer **Create location** for Place, **Create NPC** for Leader and
**Create organization** for Part of. Use the same templates as **New**.
`Create by type…` keeps the words and offers built-in and campaign types. Show the path,
template and proposed place before `Create and link`. Let the DM change the place and
refuse a place loop. Check the source note and its unsaved text before making
the new file. A refused name stays in the picker. Undo reverses the field, its Log line
when in play and the creation together. Keep the usual file checks on Undo.

On an organization or a campaign faction, show `Add member` even when the list is empty.
Choosing an NPC adds the group to that NPC’s Part of list. Keep the group open and offer
Undo there. The NPC’s file owns the result. Preserve other groups and refuse a duplicate.

Open each text field in its own row, with the words selected. Keep the field in the value
column or below its label if narrow. **Edit text fields** comes first in **Add field** and
opens the note's text fields together. Show it directly when no optional field remains.
An outside change to one field leaves other inputs and their carets in place.
Enter finishes one and moves to the next open field.
Save and Ctrl+S act on the current field in this reader. Leave other forms and unfinished
Log lines alone. Put Cancel or Discard and Save on the field's line when they fit.
Enter, Escape or Cancel closes an unchanged field. Keep the last Undo through an inspection.
With changes, Escape leaves the words in place. Discard offers Undo for that field.

Free text saves after two idle seconds or ten seconds from the first edit, whichever comes
first. During play, keep Status as a local draft until Enter, **Save status** or Ctrl+S commits the
value and one Log line together. Keep the editor open through a timer save. Each reader keeps a separate draft and
deadline for each property of each note. A relationship or visibility choice still needs
an explicit action. Restore unfinished words with their original values so the next save can
detect an outside change. Only a new edit restarts the timer after recovery. The note's prose
keeps its own autosave throughout.

Only a recovered field draft or a disk conflict needs a review. Show the changed values and offer
`Apply draft` and `Discard`, or the disk choices when versions differ. Undo can restore a discarded
review until the next field edit or review of that note in the same reader and campaign.
Opening a field keeps Undo. Undo never replaces another review or its reload backup. During
review a Log field for the same entry waits with its words, in either reader. Say why once on the
review's save row or, if the review is out of sight, in the reader's footer.
A draft whose note is gone (deleted, or another note took its place outside Splat) warns below the open note's file line, with
`Copy text` (quiet, with its icon) and, an `L` gap after it, `Discard draft` with the secondary border, as every
message action without an icon has. Discard draft lets the words go with `<name> draft discarded.`
and `Undo discard of <name>`, a result of the pane: it sits in the pane's message footer, whatever entry is open, first among
its messages while its Undo is live.
The rail's `World draft` opens the edited note in its own reader. For several edits, list each
note once per reader with `World` or `Lookup` after its name. Show `World repair draft` once
for an unsaved repair. Open it by path. When several repairs wait, let the DM choose a file.
If World and Lookup both hold generated NPCs, list each name with its reader under `Unsaved NPC`.
Applying a recovered draft writes its changes with one Undo. If the note on disk already reads as the save would write it
(for example, Overwrite adds a group that Obsidian added too), write nothing, add no Undo, and close the
review with the Info message `Your changes are already in the note.` A group change refused because Part of
could not be read closes without that message; the reason shows instead. A disk change uses the shared conflict choices.
The save that finds the disk change reads the note again for its list row and header count, as a refused Part of
write does; the draft stays as it is until the DM chooses. Below the
choices, one Small line for each field that differs says what Overwrite does to it, including the groups it
adds, removes and keeps.
If Part of could not be read, block its Change action with the unread-value message, for example
`Line 9: Part of "{link: '[[Lost Guild]]'}" was not read. Write each group as a link, such as [[Arena Guild]].`
A list written below its key names its first value that is not text, and that value's line.
The file line keeps its `Edit in Obsidian` link. A reader without a file line puts the repair below
the reason. Show Part of as `not read` and block only that action. Other fields stay editable.
Every Part of write checks the current disk parse flag before it changes anything. A refused write closes
its picker, keeps every disk byte and reads the note again, so its list row and the header count the fault. Adding or removing a readable group keeps the raw text of the
other groups. Overwrite keeps unread disk groups, saves other draft fields and shows the reason. With a readable disk
list, Overwrite applies the draft's group additions and removals to that list, so a group added outside
Splat stays. Groups compare by target, not spelling: a link Obsidian respelled (another alias, a folder
path) is the same group, and a group both sides have keeps the note's spelling on one line. A link to no
single note compares by its link target; plain text compares as written.
Null, empty and whitespace-only optional links show the empty row's action. Saving other fields keeps their
source text. World calls each file a note in related-note headings, Things to check and conflict messages.
`Also linked from` and the page links under `From other notes` name a copy of the note, or another note with the same
name, by its path (`NPCs/Rook Ambry copy.md`), as search rows do.
A duplicate note's values read as every reader's rows do: a muted label, then the value as a link that opens it. Only
Change is left out until the repair is done. Each duplicate-note repair has a muted Small consequence below it, including the first repair's retained
link target. An `L` gap separates the choices, and an `M` gap follows the last consequence.

A list in the Reader hangs: each item's mark stands in its own column and the words wrap at their own left edge
(`list_item`, `XL` a level, in every reader of Markdown). The space after a block groups an item with the items
under it: `XS` before an item of an inner list, `S` between a list's own items, as between paragraphs, and `M`
after the whole list (`S` in a compact reader). A plan row's words are one line of their row, so a mark there stays
in the line.

Task marks at the start of a list item show an empty box for `[ ]` and a checked box for `[x]`, with the accessible names `Open` and `Done`. Stored Markdown stays unchanged. Other brackets stay as text.

Use `kit::FoldHeading` for each foldable World list heading. Put the caret before the group’s
words and count. Give it a 24 px target. A press, Enter or Space toggles it. Left folds and
Right opens. The folds are the window's state for each
campaign (`WorldPage`'s list view by campaign id), never saved; a new window opens every group. A fold or an open makes
or drops that group's rows only (`list::refold`). While the search has words every group shows its matches and its
heading has no caret. Under the search line, `Filter notes`
(`kit::FilterBar`, the Library's filter part) filters by Type, Status and Tag; its choices and counts come from the
index's facts of the World notes (`ContentIndex::world_choices`), read only while the menu is open, and a filter reads
only the notes of its narrowest fact (`world_groups_filtered`), each chosen value found by its key. A status or tag has
one spelling, the World type's normal form (`world::facets`), so `Missing` and `missing` are one choice. Every way into
the list (a press, Open in World, New, a link, Back) shows the note's row (`WorldPage::take_reveal`): a filter that
hides it takes the note's own values, or drops a fact the note lacks, and a muted line under the bar says so; its group
opens; the row scrolls into view. While the search has words, a note row's second line holds the words around the match
in the note's text after its fault or the campaign-relative path that tells two notes apart (`ListRowData::second_line`, read once for
each drawn row), else its detail; the search's words are marked as in Lookup (`kit::marked`).

A selected note uses bold text and selected fill only while its reader is open. Put a short
date or status after the name in muted text if it fits. Give a longer detail, a file name, a warning
or a search match its own line. Show the campaign-relative path for plain and typed notes
that share a name. Questions, Things to check, creation and repair
keep the remembered note without selected fill. Open questions answers "which questions are open?": each question is
`Body` first and opens its note at its heading; `In <note>` follows in `Small`. Dates outside events use the same form.
Plain notes in the campaign folder and the campaign’s own typed World entries use the same editor
in World and Lookup (`world::edit::editable_text`, `NoteEditor` with `scroll_in`, `world::texts`).
Fold multiline comments to one line. Keep a registered roll table’s marker in the source
without shifting the table. Up and Down skip folded Splat data. A click still opens its source.
Use written spacing, edit formatted words in place and draw `##` headings as section headings.
The editor reads the file’s Markdown. It keeps the properties and a matching first `# <name>` title
outside the editable text (`edit::split_text`). On a fresh load, blank lines around that title and
at the start of the body belong to the file header. While the note keeps its typing history,
keep the same header boundary so Undo can reach a title typed in the body.
The original bytes stay in the file.
A plain note uses its campaign-relative path for identity. Editing its text adds no fields.
In World and Lookup, ask before giving a plain note a type, with **Keep plain note** first.
Confirming saves the text before assigning an ID. For a typed note, **Change type** previews
the current and proposed types, with **Keep current type** first. Preserve its ID, file path,
text and other values, including fields the new type hides. Both actions offer Undo.
An answer draft needs the note’s current ID. Before giving a plain note a type or
undoing that change, ask the DM to finish or discard that note’s answers in **Questions**.
Typed entries keep their ID through a move.
Package and Library entries, notes outside the campaign folder, duplicate entries and unreadable
notes keep their read-only views. The note open in World and in Lookup is one
text with two editors and one history: Ctrl+Z and Ctrl+Y in either step the note's one history, and the
other editor follows the change and keeps its caret on the same words: only the editor that asked for the step
takes the step's selection. The words follow the [autosave deadlines](#keeping-a-draft) (`FileDraft::deadline`).
They also save at Ctrl+S, on `Edit in Obsidian`, and when the DM leaves the note (another note, another
page, Lookup closed); the search index reads them when the DM leaves the note, not at each save.
Every `Edit in Obsidian` link tries once to save eligible World text for that exact file before
opening it. If the save fails, open the file for repair and show why Splat kept the draft, for
example `Splat kept your draft because the file changed outside Splat.` A failed write shows
`Splat could not save before opening Obsidian.` with the writer’s full reason below it.
The warning follows the draft’s current state until the DM resolves or dismisses it.
Offer **Retry save** for failed writes. Show the reason once, at the file warning
during an external edit or above the affected text in the reader.
`Show file` and checks of the warning never try a save.
When the DM closes Splat, try each pending or failed World text save once before checking for
work that needs a decision. Leave conflicts and missing files for the DM to resolve. Every World write to
the note's file (a value, a Log line, a tick, a rename, applying a recovered draft, an Undo) goes through
`texts::Texts::write`: the unsaved words are saved first, as an ordinary save, and then the change is written over
what that save wrote, so Splat never makes its own disk conflict. A failed save stops the change and says why.
While the text is in conflict, no act writes the note: it refuses until the DM chooses. An act's Undo is made from
what the guarded writer did (`note_draft::WriteUndo`, also the session note's): it looks at the file, never the
draft, puts back exactly the bytes the act's write replaced, and refuses while the note has words not saved. Words
typed before the act were saved before its write, so the bytes its Undo puts back hold them. When
the file changes on disk under unsaved words, keep the editor, caret and typing history.
Pause writes to that file and keep the draft locally. Below the text show
`<name> changed on disk. Your draft is safe until you choose.` Offer `Copy my draft`,
`Compare changes`, `Use disk version` and `Overwrite with my draft`.
Compare opens a scrollable snapshot of the draft beside the file (`DraftComparison`).
Let it grow with the window. Typing marks it `Out of date` until `Refresh comparison`.
Copy and Overwrite use the latest words in the editor. Overwrite keeps the file’s
properties and offers Undo. Reload offers `Undo reload` until the next edit.
Return focus to the editor after a choice. Show `Text saved to file` only after a confirmed write.
Check for a read-only file or campaign folder when opening a note and at the normal disk check.
Warn before typing that changes stay in a local draft. On a canvas or screen tile, keep
the editor and offer `Choose in Lookup`. Overwrite replaces only the bytes the
comparison shows: when the file changed again since, nothing is written, the footer says `The file changed again.
Nothing was written. Look at its words below, then choose.`, and the comparison shows the new bytes (the session
note's Overwrite has the same guard, in the shared `note_draft::FileDraft`). Every write of a note's file goes through
one guarded writer (`file_act::write_guarded`): a read-only file keeps its bytes, and the text keeps its words with
`This file is read only. Make it writable, then Save again.`. Every World write names its note and writes only while
the file is that note: a file at the path that holds another note is not this one (`<file> now holds another note.
Nothing was written.`), also for recovered fields. A note that went comes back, at its path or another, and its waiting
words save again. Escape first clears a selection. With no selection it leaves the text
and keeps Lookup open. A moved typed entry keeps its words. Words whose note is gone or cannot be read wait in the footer of the reader where
the DM wrote them, whatever note is open: `The note for your unsaved text of <name> is gone from its folder. It was
deleted or moved out of the campaign.` or `Your unsaved text of <name> waits: its note changed on disk and cannot be
written now. Copy the text, or repair the note.`, with `Copy draft text` and `Discard draft`; `<name> draft discarded.`
has `Undo discard of <name>`, which puts the draft back whole, its words with the bytes they were based on: when
the note's file came back with other bytes, the DM gets the conflict choice above. A second copy of the note offers no
editor; words typed before it are saved to the file
Splat read while it still holds the bytes Splat read. The close and campaign-switch guards count unsaved text, once.
A line ending is not a word: the text is read with `\n` endings (`\r\n` and a lone `\r` too), and a note whose text
the DM changes is saved with `\n` endings throughout, head and text; a note the DM only reads, or changes only by a
value, keeps its bytes. The conflict view compares the texts as read.

Each question has a box before its words, the theme's checkbox with a 24 px target and an `S` gap, named
`Resolve: <words>` for an open question or `Reopen: <words>` for a resolved one. A tick writes `[x]` into that line of its note at once, through the World's write path, only while
the line is as it was read; otherwise it writes nothing and the pane's footer says `This question changed in <note>.
Nothing was written.` Its result, `“<words>” ticked in <note>.` with `Undo tick “<words>” in <note>` (`Undo tick` where the line has no room for it), sits in the pane's footer, kept by
the note and the line, newest first. An open draft review for this note blocks it (`Save or discard your edit of <note>
first.`). A question in a note without properties, which Splat does not write, keeps the box's room and has no box.
`Things to check` lists advice (no summary, nothing points here, pages to write), not faults: its row counts
suggestions (`3 suggestions`), and `needs fixing` stays for faults only. An entry with nothing written yet (a title
and no words: its body is still what New writes, `world::new_body`) waits to be written (`checks::Page::Unwritten`); a
heading the DM added or a picture alone is written. No check of an unwritten entry's text or ties
reads it, so a new note raises no suggestion.

Broken notes stay under Cannot be read. A note that cannot be read is an error in its row, the header count (and
Lookup's) and its pane: each row's second line is the error icon in the error colour, then the cause in muted words; a
long path wraps and is never cut. Every other World row fault (a broken link, `Same note in two files`, unread values,
table faults) is the warning icon in the warning colour before the muted words, as Library's rows are. The group uses the same gap as folder headings. They use the Campaign repair source editor.
In World the editor and its save row fill the pane and end together before the scroll bar.
The two-version comparison after an outside change also fills the pane. The save row says `Invalid` while Save would refuse the draft, changed or not (the
message above it names the cause), as Campaign's and Library's do: a path outside the folder, text that cannot be read,
or an identity the campaign does not allow. These checks read no file. A readable unchanged draft says `No changes`;
otherwise it says `Unsaved`. An Overwrite that these checks refuse writes nothing and shows only the cause: `Not
saved.` is only for a failure on the disk. A Save that then fails on the disk
(read only, missing, a write error) says `Not saved` with Save's reason, and Save is no longer
primary. Nothing above the editor comes and goes: the repair's reason (Save's refusal or the disk's failure) and its
results (`<file> draft discarded.` with Undo discard, the reload result with Undo reload) share the one message space
below the save row (`design::message_space`, two text lines high, scrolling inside), so the editor never moves. A
result with a live Undo comes first, so its Undo is on the space's first line, and the reason follows it in the same
part; with no such result, the reason leads. An edit ends both Undo results, and then the reason leads. That cause belongs to the draft: an edit, Discard, Reload (also when the file holds the draft's words), the
file followed from disk, or a successful Save ends it. Keep a [local draft](#keeping-a-draft) for each
unfinished repair. A campaign switch waits for the repairs. The unreadable count in the header opens the first broken
note's repair, keeping other repair drafts. A note that the system will not read (not UTF-8 text, or no
permission) cannot open in the source editor. Its pane keeps the title and a file line with only `Show file`: no
editor link, because no editor can open the file either. When a change such as Part of finds an open note that can no
longer be read, its error and the note's file line also offer no editor link until the file reads again. Its pane leads with an error that
names the file only as `this note`, because the title and file line name it (`Splat cannot read this note as text.`),
then gives the recovery in plain words at the reader measure, with `Try again` and `Close note` (which closes the pane;
nothing is in progress), each with the secondary border, the first border at the message text and the second the
typed choices' shared gap after it (a `PagePlaceholder`; ruling M23: round 18's `L` gives way). Technical details below holds the system's words. Its row's cause is short
(`Not a text file`). Try again reads the folder again: a fixed note opens in the reader, a note that is
still broken opens its repair, and a file moved or deleted outside Splat ends the pane. Splat never writes that file.
Every other World message about a file that the system will not read or write, away from that file's pane, names the
file and the recovery, never the system's words. A rolled table selects the matching row, marks it with dice and
states the result below in UI sans, on one line reserved under the Roll row from the start, the paragraph gap `S`
under the row, so a roll moves nothing below the table. Reveal the full result on hover. A longer result ends in `…`; its hover keeps it whole.
Show Copy and Add to Log next to a matched result. An invalid roll keeps the typed words
for correction, clears the highlight and offers neither action.
**Roll** and the field for the DM's own dice (`Your roll`, named `Your roll for <table>`) are one control high,
side by side. While the field holds a value, show Enter inside it. Roll still rolls randomly.
Typed rolls use well fill, a centred placeholder and dice as the column heading. A marker's optional `per` word (`day`, `watch`, or hours such as `4h`) says how often a journey's
encounter checks roll the table; a word that Splat cannot read adds the warning `Splat cannot read how often to
check (“per fortnight”). It rolls one check each day. Use day, watch or hours such as 4h.` under that table, which
still rolls. Every warning under a table is a `Body` message, the interval warning and a fault in the rows alike.
`Cannot roll` stays the words for a fault in the dice or the rows. Fixed headers cover passing rows with page fill
and a hairline; a cell whose first lines pass under the header shows from its first whole line below the hairline,
so no cut line of text shows there and a tall wrapped cell still reads to its end.

When the name is valid, show `Will save <path>` on every generated NPC card. Use the folder
that holds most of the campaign’s NPCs, or `NPCs/` when it has none. World and Lookup name
the tables used and show any warnings.
With no table sources or warnings, put `Built-in names.` after the actions. In World, follow it
with `Copy the marker` and explain how to set up a names table below that row. Copy the exact
marker line and show `Copied` for two seconds in the same space. In Lookup, `Use your own names`
moves the same NPC to World. The note editor omits table setup. Keep the marker out of the card.
Table warnings name the affected part. Show the marker key on hover.

## The encounter ledger and editor

The Encounters page, the encounter editor, the group editor, the creature pane and Rules and runs each have one message
footer (`Footer`). The page's footer holds its kept results with their Undo (a discarded draft, a deleted run, a removed
group or encounter), newest first, then its errors, then the run folder's warning. The editor's footer holds the
discard's result, a group taken from the encounter, the roster replacement's result, then Save's reason (the last
refusal, an empty group), then the encounter file's flags as typed faults: an unread roster row in the error tone,
any other flag a warning, the last one with the file's line (path, `Edit in Obsidian`, `Show file`). The creature
pane's footer holds Save's refusal; its body fills the room under the heading and actions (the creature's text is
an editor as tall as its room). The group editor's footer holds the discard's result and the
member results with the newest first, then Save's reason, then the file's warnings. Rules and runs gives its form to its pane
(`Footer::pane_then`): the footer starts `S` below the form while the form fits, and is pinned at the tab's bottom only
when the form scrolls. Its messages are read from their owners after the form's acts, so the frame of an edit, a
Discard or a failed Save already shows what that act left. It holds the discard's result, then the reasons: the unread
choice's warning with its file line, and last an act's error, so a failed save never moves the choice the DM pressed.
The run folder's block on Link and folder holds its own messages in the same order: its discard's result, the folder
move's warning with its two choices (it is why Save run folder waits), and last its commit's answer. Faults that belong to one
row, member or field stay there.

Encounters has a list on the left and the selected file on the right. Each pane scrolls on its own.
The splitter keeps the width the DM chose. Size the side panel from the space beside the rail.
Use its minimum width when that keeps both panes side by side. With less room, the details
sit below the list. A short list takes only the height of its rows, up to half the available
height. The header holds New encounter…, New group… and
Reload from disk, in that order. One footer holds the results and Undo across both panes.
Call the saved fight a fight in controls, messages and help. Keep the names of files, folders and settings.

Keep the Ready to run, Groups and History tabs below the search. Show each nonzero match count
and remember the selected file on each tab. In progress starts Ready with Resume fight on each paused fight. In Groups and History, collapse several paused fights into one link to Ready. Keep file warnings visible.
Omit it when empty. Separate it from the selected tab’s rows with a rule and `L` of space.
Groups keep their encounter headings and label the XP column once above all groups. When encounters share
a name, Ready, the group headings and their details show the same folder or file as Belongs to.
History keeps its session headings. A run folder fault gives both reasons even with History closed.
In progress gives the file warning and Show file once. History refers to the same unreadable
file by name. Leave it out of both fight counts.

The search finds encounters, groups and fights by name in any case. It reads the name index and selects
a tab with matches when the current tab has none. Escape in the field and Clear empty the search
and return to the starting tab unless the DM chose a tab during that search.
The list keeps its scroll position for each tab and search. It draws the rows in view and keeps the
scroll bar's lane. XP lines up at the right, followed by difficulty or the group count and the menu.
A ready fight linked from a plan says where, for example `Planned in Sessions 4 and 7`. Link each plan
by session ID in the details. If two plans share a session number, show the total number of sessions
in the list. Add the relative file path to each repeated number in the details and the menu.

Select a row anywhere on its name or facts. The Edit button opens the editor.
Give a Ready row a separate Start fight button. The arrows move the selection by file, past headings,
reasons and unread files. Enter resumes a paused fight, returns to an open fight, edits an encounter
or group, or shows a past fight’s log. Ctrl+Enter starts the selected Ready fight from the list or
its search field. Show Ctrl+Enter on Start fight and Enter on Edit encounter in the Ready pane and
row menu. Shift+F10 and the row’s menu use the same commands.
Keep the menu inside the list, clear of the scroll lane and splitter, even when
the panes stack. Delete removes the file when its menu allows it. The selected row has a mark and a
fill. The detail pane starts at the top when the selection changes. It shows the full name, actions,
roster by side, Read-aloud and notes and loot from the saved note. Fit side tables beside
one another when there is room. Use the same counts in the list and pane. Combine matching
creatures on the same side and keep distinct changes and notes separate. Omit single counts and
skip CR for a side where no one has one. Keep the source loot link in view when Lookup changes
the layout. Leave `XS` between the preparation and the
scroll lane. A run labels these as encounter preparation.
The saved note gives the preparation, and only the run gives the state of play. The group's pane
holds its member faults and repairs. Both panes say `Check members` when part of a group can join.
They say `Cannot join` only when the whole group is blocked. Each member appears on its effective side.

An encounter with an unfinished run appears in In progress. History offers Continue fight
or its reason before the log opens. Distinguish starting a new fight from continuing the old one.
Open log and rewards below the facts. Keep Edit and the other actions in the pane’s menu.
Put Start fight first in the Ready row menu. Keep Delete last, below a rule. When Ready is empty,
point to History if it has played encounters. For a retired encounter, `Keep in Ready` writes the
option in one step, leaves History open and offers Undo while the file still matches. The option keeps an
encounter in Ready during and after a run. During a run, Start fight is blocked with a reason to
resume from In progress. The option explains itself on hover. The Ready tab counts all Ready rows,
including these repeatable fights. The menu always has `Delete encounter`. While a saved fight
names the encounter, the reason reads `Its saved fights keep it. Delete them first.`
Ready rows name creatures. Use the roster’s row count to block Start for an empty roster in Ready
and History with `Add participants first.` The selected pane gives the reason `This fight is open.`
with the link `Back to fight` or says `This fight is unfinished.` Keep the full reason on hover.
End each blocked reason that is a sentence with a full stop.

Paused rows show Setup · Paused or Round 2 · Paused and Resume fight. Start the detail line with
the fight icon. Put the save time before the last action and let the details wrap. Open rows use
status links Setup or Round 2 with the save time below. Every unsaved-draft status in the rail
(`Encounter draft`, `Group draft`, `Creature draft`, `Run settings draft`, `Library draft`, `World draft`, `World repair
draft`, `Package selections draft`, `Session folder draft`, `Run folder draft`, `Encounter folder draft`, `Group folder draft`,
`Campaign details draft`, `Recording settings draft`) is a `status_link`, as `Unsaved NPC` is: it opens the page, and the
tab, that holds the draft.

**Encounter difficulty** (F1) is passive words at the end of a line that exists: `Low`, `Moderate`, `High` or
`Above High`, from `difficulty::Scale::weigh`, the one computation. It compares the XP of every creature against
the party with the party's budget from the campaign's rules (`splat_rule/parameters/per_character_xp`). The word
is in the line's own type in `text`; its numbers and separators are `muted`; it has no icon and no state colour,
because a colour would be a verdict. Its hover and accessible description give the budgets: `Budget for 5 at
level 3: Low 750 · Moderate 1,125 · High 2,000` (`at levels 3 to 4`; `for the party of 5` when the roster has no
character). Whom it weighs is one choice (`Scale::weighed_party`): the roster's characters; with none, the
campaign's party; with no party at all, the party that Campaign → Rules and runs states under **Difficulty**
(`Use a fallback party`, N characters at level L, saved as `splat_weigh_for_characters`
and `splat_weigh_for_level`), which the hover names
`for a stated party of 4`. It has one form on every line that shows it (`Rating::parts`, drawn with `difficulty::append_form`):
`XP 1,050 · Moderate (up to 1,125)`. The number in brackets is the word's limit; `Above High` has none
(`XP 2,400 · Above High`). In the editor the Enemies heading shows the number of creatures and the same rating. Keep the rating above the scrolling roster or in the narrow tab row.
Use NumeralLarge for known XP and Heading for the difficulty. Give the budget its own muted line below.
For a partial total, use Small and give the known XP and missing count, such as `XP 400 · 1 creature has unknown XP`.
Below 760 px the tab row ends at its right with the rating. The selected Ready encounter and a planned fight’s row show
the same form. The list puts XP and the word in separate columns. In a narrow list, give the
name two lines and leave the difficulty word to the pane. Where a line
has no room (Q-s), `5 party` goes first (it is the same on every row),
then the limit (`XP 1,050 · Moderate`), then the XP number, then the creature summary from its end, by whole facts
and members (`Cinder Tyrant, … · High`): the row answers "what can I run?", so the creatures stay longest. The
row's hover and its accessible name keep the whole line. A fight with no word because an input is not known says
`XP not known` in the word's place (`Difficulty::form`). R31: the reason drops its names only when every creature
that the line still shows lacks its XP; then the line already says whose (`Nameless Thing · XP not known`).
When a creature with a known XP is shown beside them, the reason keeps the names of the missing ones (`Wolf,
Nameless Thing · XP not known: Nameless Thing`): saying whose input is missing is worth the repeated name. When
the summary has given way and no longer shows a missing creature, the reason names it. "Shows" is decided by the
member's identity (the name it is called by: a renamed `Shade (as Nameless Thing)` is `Shade`), never by parsed
words; facts such as `Changed` are not creatures. The Ready row and the plan row use the one rule
(`Missing::unsaid`).
With no table or no party, or nothing against the party, the line is as before. A row with an unfinished run shows
no word. Arrivals names what the XP is for: a group's heading says its side, its member count, then `Fight after:
XP 450 · Low`, the fight once the group joins (`Enemies · 3 members · Fight after: XP 450 · Low`, the order of the
Encounters list and the plan). R1: every group that can join says `Fight after`, also a group of allies and a fight
with no word (`Fight after: XP not known: Ghost of the Mill`); with no form at all the heading says the group's own
XP after its count instead. `Fight after` and its word never give way: the limit goes first, then the member count,
then the side, then the XP number, through the one difficulty line (`difficulty::Line::fight_after`); the heading
never adds a line. The answer is worked out when the encounter, the saved sheets or the rules
change, and when the editor's draft changes; never on a frame with no change.

A Ready row's menu has `Duplicate` after Edit encounter: a new note in the encounter folder with a new id and the next
free name (`Bridge Ambush copy`, then `Bridge Ambush copy 2`), with the roster, loot and text, and none of its saved
runs or History. If groups belong to the original encounter, the result says how many stayed there.
The name and the file are chosen together: a name that an encounter has, or whose file is there, takes
the next number. The copy is made as Copy to campaign makes one (`content_workspace::fresh_copy`, the one list of what
a copy does not keep): no key, not `Keep in Ready when played`, and `\n` line endings. The copy opens, and its result, `Made Bridge Ambush copy from Bridge Ambush.` with `Undo copy
encounter Bridge Ambush copy`, shows in its editor and in the list. The copy owns its result by its id: another
Duplicate keeps it, and it ends with its Undo, a reload of the campaign, or a read that no longer finds the copy. Undo
removes the copy only while it holds the bytes Duplicate wrote, its editor has no changes, and Delete encounter would act on it
(`list::removal_blocked`, the one test for both: a saved run of the copy keeps it); otherwise it says why and removes
nothing. A write or a removal the system did not confirm says so in the footer.

A Ready row's menu has `Delete encounter` after Duplicate. In the detail pane, Edit sits beside the menu,
which holds only Duplicate and Delete encounter. A saved fight can block deletion.
Give the reason on the action. After deletion, name the encounter or group in the result.
Its Undo restores the file only when no other file has its path. Each removed note owns its result and its Undo, until that Undo, a reload of the
campaign, a new removal of that note, or a read that finds its id or its path in the campaign again (a sync
put it back, or moved it): a removal of another encounter or group never ends it. The Undo reads the
campaign first and writes nothing when the note's id or path is in use. A plan line that linked it gets no row, and its link in the note has the
hover `Not found in this campaign`.

Selecting an ended fight shows the read-only final state. When Start another fight is blocked, name that action beside its reason and offer Edit encounter. Keep HP aligned after names and
wrap conditions when needed. Keep the Log and rewards toggle, Start another fight and menu on one
line. The toggle adds the rewards below the final state, then the combat log. Whole run from a plan
opens that expanded view. The live fight stays open. Reward actions write to the session note.

Show `Rewards` in place of the session name when the detail already names that session.

### Rosters and search

Party starts folded. Its button shows the member count and the level range when all levels are known.
Opening it shows each row in its saved place. Keep faults, changes and open forms visible when folded.
Count each creature on its effective side, including a side set in Changes. For a custom side, show
`All members of Night watch are hostile to the party` below the side picker, using the side’s name. It starts checked. The choice applies to the whole side
in the encounter or group. A group supplies the choice only for a side new to the encounter or run.
Count Enemies and custom sides hostile to Party for difficulty and XP, including survivors and awards.
A neutral creature keeps its row and turn. The group’s own XP still describes all its creatures.
If there is a third side,
use Other participants for the total outside the party. Keep each existing row, count and changes
even when two rows have the same name. Keep read-aloud text and notes in one field.

Choose for this campaign adds the selected package entry to campaign search. Show the result, any refusal and Undo package choice here. Add remains a separate step.

The three Add participants tabs each keep their own words and focus their search when selected.
Enter in either editor’s name field opens the Add pane and focuses its search, even under tabs.
A healthy group has a Members button. A partial group offers Who can join with a warning
and identifies who needs repair before Add. For later keeps the roster
as the destination. Number new groups when their default name is taken. Use the card number to tell equal names apart
in the destination picker, the current target and Lookup. Lookup’s Add command and drag label name
the destination, including a group in a plan. The destination picker checks the current target. Creatures keeps the search, filters (including Habitat),
sorting and the repair actions. Groups searches saved groups available to any encounter. Put eligibility below the controls and open the member list directly under that row. Keep Add in place.
Let a group name wrap above its actions when they cannot share a line. Add copies the members
that can join to the starting roster with their sides, counts and changes. Preview the resulting
starting difficulty. Say which sides take a different relation to the party in this encounter.
For later makes an editable copy of the complete group for this encounter. Repair missing members before
copying. Undo copy and Undo add act independently. Editing, removing or saving the copy ends its Undo.
This includes a member’s pending reward or effect. Before a group moves to another encounter or
becomes shared, finish or clear that group's pending choices. Other groups keep their own choices.
The copy keeps the group’s notes and changes and does not affect starting XP. Both actions
leave the original group available to other fights. Party lets the DM add one missing member or the whole party. Enter only adds. The separate Remove control uses the same Undo as the
roster menu. The other tabs leave the creature query and filters intact. Group editors show only the creature finder.

In both editors, Add, Enter and a drop increase the last row’s Count when it has the same
creature on the same side in the same roster or group. Start a row for a different creature,
a full Count, a named NPC, or a row with its own changes, starting values, controller,
initiative group or copy in progress. The result menu offers `Add as a separate row` by right-click or Shift+F10.
Never combine existing rows. A saved group’s Add keeps its members and counts together as prepared.
Start fight gives each creature its own state and uses the campaign’s initiative rule.

Add, Enter and a drop leave `Added <name>.` with `Undo add <name>` in the editor footer. An encounter
row owns its result. Add party and a saved group’s Add each have one Undo for the rows they added
together. Give repeated groups’ Add results and Undo actions their current row numbers.
A group member owns its Add. Adding one more to the last row also says `Count is now 2.`
with the new count. Undo takes back only the increase or the added rows. Other rows and notes keep
their edits. Changing or removing an added row ends that Add’s Undo. Save ends the draft’s results.
Undo discard restores them with the draft. Adding a Library copy has its own Undo. It takes the row
back and leaves the file for the Library’s Undo copy.

Creature stats use CR, XP, HP, AC in search, rosters and groups. Party rows use HP, AC. Label maximum HP in search and preparation. Show saved sheet totals with connection state and last read. NPC search keeps fixed
CR, XP, HP, AC columns, then `NPC · as Guard`. NPC roster rows put `as Guard` last. The main source has no suffix;
other sources and campaign-owned entries show source or Campaign, including roster rows; a search result shows
it after the name, so the stats line keeps its room. Beside the filter, Name becomes Best match while searching. It puts exact matches first. CR puts the
lowest rating first and unrated creatures last. Recent puts the last twelve creatures added in this
window and campaign first, newest first. All orders keep approximate matches last. Align Add at
the right edge, at least `L` after the widest facts. Reserve room after Add for Open in World only
when a result needs it. Hover over Add or focus it to preview the named creature’s effect on starting XP and difficulty. Keep the preview clear of Add.
A group target has no starting XP preview. A roster row’s inline Count
works like a group member’s. Show each added or copied row. Keep Edit and the menu at the
right edge. Duplicate gives its copy the keyboard. Drag the name or facts to move a row within
its roster or group. Mark the drop before or after the destination. Menu moves, Alt+Up and
Alt+Down move the same row and keep the keyboard on it. Look up both rows in the same draft
when the move takes effect. When Edit opens a long form, scroll the name and Count into view
with the first fields. When Replace opens a picker, show the picker even if the fault above it is long.
Show the quantity once beside a Count control. With no control, a row of three says `3 × Wolf`.
The roster tab, difficulty and summary count it three times.
A party member counts once and has neither Count nor Duplicate. Reject repeated references to the
same character before saving. Show starting and maximum HP together, plus temporary HP when set.
Keep the starting and temporary fields with Maximum HP. A different draft
starts with empty search. Names use text colour and underline on hover; a creature name opens its stat block,
with Add as the one result button. Named NPCs say In roster after Add, in the same checked status as Party in
roster (its check, word and colour). The Party tab shows all saved members and marks those already present In roster.
The default search omits members already present until the DM searches by name. The search keeps its
ranking until its words, filter, roster or campaign read changes, so a repaint ranks no creature.

Encounter and group searches include NPCs and add their usable stat block with the existing display-name
override, without changing the saved encounter format. A missing NPC stat block stays visible with its name,
blocked Add reason and Open in World repair. Unreadable package creatures retain filename and error line in
the roster; Open in Library opens repair. A creature that two files claim says the short cause on its row,
`Same entry in two files` (`Same note in two files` for a World note); the sentence with the file names is on the
row’s hover and in the message the check gives. Deleted creatures keep their last known name or
Missing creature, plus a warning such as `Enemies · Not found. Its package entry was deleted.`
When Start refuses a deleted creature, shorten the row warning to `Missing creature`. Keep the
explanation and `Replace missing creature` together in the footer. Only a deleted creature
offers replacement. An unreadable creature offers repair in place of Edit. Use the same tone
on the row and in the message.
`HP not set` has the warning status (icon and words) in a search result, a roster row and a group member.
An unreadable file is an error (the error icon and colour in the row), and a deleted entry is a warning. The
check that finds the fault records its kind, and the message takes its tone from that kind, never from its
words. A roster fault names the row as the DM sees it, `Row 2 (Cinder Wolf): …`, never its stored key or a
stored field name. `Done` in a roster row's changes brings that row whole into view in the roster's column, the least
scroll (`design::reveal`, owned by the draft). A Start fight that such rows refuse is answered with a `Refusal` (ruling M7) in the
editor's footer, in place of the check's sentence: `No fight started from Bridge Ambush. The creature of the 2 Cinder
Wolf rows was deleted. Choose replacements first.` (an unreadable creature's file:
`… Splat cannot read the file of Cinder Wolf. Fix Cinder Wolf in Library first.`, which names the creature's Library
entry, not a row's changed name; two files that claim the creature, a warning: `… Two files claim the creature Cinder
Wolf. Fix Cinder Wolf in Library first.`; a creature whose package is not loaded, a warning, never "deleted": `… The
package Ashen Marches of Cinder Wolf was not found. Add the Ashen Marches package in Campaign → Packages first.`;
issue #530). Every other fault that Start's check finds is answered in the same form, each with its own typed
cause in the editor's words and its step (`… The encounter has no name. Enter an encounter name first.`, `… The
starting HP of the Cinder Wolf row must be a whole number, 0 or more. Change the starting values of the Cinder Wolf row
in the roster first.`, `… A hostile side is missing. Repair this encounter in Library → Campaign only first.`;
issue #530, item 4). It shows while the draft is the one
Start checked and the check holds: an edit hides it, an Undo back to that draft shows it again, and a Save, another
Start, a reload or another campaign ends it. Creatures of several unreadable files keep the check's sentence. Replacement search has Clear, a count, paging and a no-match message. Replace… uses the shared creature row with CR, HP, AC and Use. Replace all matching rows defaults to
on and retains names and starting values, with one Undo. In a group's editor, Use says `Replaced Unknown creature
with Ember Cultist.` with `Undo replacement` in the editor's footer, where Remove's result goes; the newest member result owns
that line. Undo puts back only the creature, so later edits stay; a move or a removal ends it.

`New creature`, a quiet action beside the heading in Add participants, makes up a creature that is in no package
(T8): the creature pane opens in Add participants' place, headed `New creature`, with its name taking the keyboard,
then Hit points, Armor class, Initiative (its bonus, `+2`) and CR (`2`, `1/4`). Its first Save writes it as this
campaign's creature in `Creatures/` and adds it where Add puts a creature; its XP counts as any creature's does, from
its CR. That Save leaves `Made creature <name>.` with `Undo make creature <name>`, owned by the creature's id, in the
editor and in the list (a discarded encounter draft does not hide that the note is there). Its Undo takes the
creature off the open roster and removes its note, only while the note holds the bytes the Save wrote, its form has
no changes, and the open encounter's saved roster does not name it; otherwise it says why. A name that another entry
has gets the warning Copy to campaign gives (`copy_dialog::name_taken_warning`, one rule for both) under the name,
before Save. Hit points and armour class take the one check the run's Arrivals uses (`ad_hoc::hit_points`,
`ad_hoc::armor_class`).

A roster row whose creature has no XP says `XP not known` in the warning tone on its second line, with the
link `Set CR`: it opens the creature pane with its CR taking the keyboard (the link's hover names the file whose CR does
not read). `Make it yours` and `Set CR` open a package creature the same way: as a draft of a campaign copy, headed
`Copy of <creature>`. The roster marks the row with `Copy goes here`. Refer to that mark in the pane
so a folded party does not affect the instructions. The copy follows the row’s key through moves and draft recovery. Undo discard
for a copy belongs to that encounter, even when another encounter has the same rows. If its row is
gone or holds another creature, Save creature waits for the DM to restore the row or choose `Use a new row`.
Only `Save creature` makes the copy and puts it in that row or adds it as a new enemy. Closing the
pane leaves no copy and the row as it was. The copy is work no file has yet, so its form says `Unsaved` from the start: Save makes it with no field changed, and `Discard creature changes` keeps its Undo. The focus is part of the open: a refused open (another creature has changes)
changes no form, no focus and no text. On a creature that has a note, Save checks and writes only the fields the DM
changed, so a value the reader accepts and the form does not show (`None`) stays. The pane's CR is saved with its XP
and proficiency bonus (`1/2 (XP 100; PB +2)`), and keeps the challenge words the field does not show
(`None (see the lair)` set to `2` is `2 (see the lair; XP 450; PB +2)`). `Discard creature changes` keeps the form
whole, with `Undo discard of <name>`, until another creature form opens.

Roster rows and group members show the side first in the facts below the name. Use the same order
for stats and put the Changed link last. Keep Edit and the menu together on the right.
When several additions or moves have the same name, each Undo shows the current row number.
A group’s name distinguishes rows in different groups.
The names in saved preparation and Open in Lookup in both row menus open the source creature by ID. Menus hold ordering, duplication, Make it yours (a package creature) or Edit creature (the campaign’s
own) and Remove. A menu choice’s
reason (`Already last.`) or help line (`Edit a copy in this campaign.`) starts at the choice's words, after its
padding and any icon. In a menu with any choice that has an icon (Move up, Move down, Remove), a choice without one
keeps an empty icon slot, so every choice's words start at one x. The reason or help line ends that padding (`S`)
before the menu's right edge: the menu asks for its width with
both, so a long note keeps the right margin and wraps before it. A row menu opens below or above its button
inside the pane that holds the button, never beside it over a splitter or scroll bar; while it is open, the pane
keeps its button in view, also after the window shrinks. Side
pickers offer Party, Enemies and Other…; only Other opens a name field and replaces the value. A roster row's `Remove` says `Removed <name>.` with
`Undo remove <name>`, as a group member's does; the row comes back at its place. Each removed row owns its
result by its own key, so removing another row keeps it, until a Save or Discard of the draft. Changed stays
at the end of the second line as one collapsed link. Shorten muted detail first; keep `as <base creature>` and
the full change link, removing source before base creature. Wrap after a separator. Remove a source whole without an ellipsis;
hover keeps the full detail. The ` · ` before the link has the same blank on each side as the separators between
the stats: no item spacing is added around it.

An unread roster row stays visible by participant name and line, with its file line (path, Edit in Obsidian and Show file). The roster also shows that row in its place among the rows that read: its name with no number (the run will not add it) and `⚠ Line 20 not read` in the warning tone, so two rows of one name stay apart. The warning is a reason in the editor's footer, so a fault that comes or goes moves no roster row, field, Save encounter or Start fight. The last warning ends with what to do, and its file line starts at its words. Start fight is blocked until the DM repairs or explicitly removes that row. Plan starts use the same check. A resumed setup keeps the warning and blocks Start round 1 while its source has unread rows. Saved run participants stay intact.

The encounter and group editors start at the left. The toolbar and search end at the same edge.
Search follows the usual side panel width up to `READER_MEASURE` (488 px). The DM can drag the
encounter's search from 340 to 640 px. Below 760 px of page width, search and roster take turns under tabs.

When the Encounters page can fit the roster, creature search and Lookup together, give Lookup 30%
of the width after the rail, up to 440 px. Leave at least 760 px for the editor. Give creature search
30% of the remaining editor width, up to 488 px. Both start at 340 px or wider. A saved width takes
priority. Keep the usual Lookup width when the page needs tabs even at the narrowest Lookup width.
Closing Lookup restores the editor's usual layout.

When the space left after search and the scroll lane fits a 488 px roster, a 32 px gutter and a 340 px
writing column, put notes on the left and the roster directly beside search. Notes take 45% of the
space for both columns, up to `FORM_WIDTH` (560 px). Start short notes at eight lines on a
1080 px screen and nine at 2160 px. Let the box grow with the text up to about a quarter of the
window height, then scroll its contents. Fight options follow the notes.
The roster grows up to `LIST_MEASURE` (880 px) to keep actions near names. Put groups and then loot
below it, close to their pickers. Keep notes, roster and search together. Once the columns reach
their limits, leave spare space to the right and align the title above the notes. Notes and roster
scroll together. An open group uses the same layout for its members and notes. Inside an encounter,
a group's notes stay with its members.

With less space, show the roster, groups, loot, notes and Fight options in that order.
Keep the same section headings at every width. Let the party description wrap beside Open Settings.
The Party tab says where party members come from in the DM's words: `Party members come from the sheets Splat
saved last.`
Resizing keeps unsent notes, focus and scroll. Beside the roster, `This campaign’s
creature` ends its Name field where Save creature ends. Its save row follows the save row rule (`save_row`): the
word and Discard (which also closes the pane) at the left, Save creature at the right. When they do
not fit together, Save creature stays at the right on a second line.
The focused draft can have the primary Save. `Done` sits at the right of its heading line while nothing is changed, and that line keeps
one control's height, so the save row never moves. Rules and runs puts its save state, Discard and reasons at
the start of one row with `Save run settings` at its end; without room, the state's words wrap before Save. After
a Save writes (also a repair), the row says `Saved` until the form's next edit, another campaign, or a change of the
file's rules outside Splat; an edit put back then says `No changes`. Each combat folder follows the same rule, including
a run move. Each Save reads the campaign again and keeps the other drafts and their answers. A run
settings draft is only the fields the DM edited, over the file's values, so a read brings in every field the DM did not
touch; a field that changed in the file too is a conflict, and Save waits with its reason while the draft's warning
offers `Keep my changes` (Discard takes the file's).

Both builders start with a back arrow and the destination name. Pin one save row above the scrolling
fields. Keep the state and Discard on the left and Save on the right. In the encounter editor, put
the secondary Start or Resume action after Save. Reserve room for the longest label in the current
fight state. Show Ctrl+S only on the Save it activates.
The focused creature and the encounter each save their own edits. The Roster tab leaves a hidden
creature draft untouched. Use This creature to return to it.
The editable name uses Title. When notes have their own column, the name shares the toolbar and
stops at `READER_MEASURE`. Otherwise it starts the next line and ends at the roster’s edge.
Keep its width as the save state changes. Let the save row wrap at narrow widths. While Save would refuse a
changed draft (a roster row with no creature, or the refusal of the last Save while it still holds), the save row
says `Invalid` and Save and Ctrl+S are blocked with the cause; otherwise a changed draft says `Unsaved`. A draft whose
rows match the file again, as after `Undo replacement`, says `No changes`. If an item, roll or effect is
pending, offer Review with its owner in the header. Review returns to that field without submitting it.
When a pending choice alone holds Back, name the loot, side or effect that needs attention.
If a file changed, summarize changes by part. Fold the original lines under `Compare source text`. Give long comparisons the extra height as the window grows.
The summary, count, marks and navigation treat two complete links to the same creature ID as
equivalent. Keep both spellings visible. A note containing that ID still compares as text.
When a discard also removes the note, name both actions in the result. Undo restores both.

A replacement belongs to the rows it changed. Undo restores just those rows and keeps unrelated
edits. Saving the encounter ends the replacement result and its Undo, including when Start saves first.
Save encounter updates the open fight’s read-aloud text and notes in Prep. Its roster and combat
state stay, and other changes wait for the next fight. Put this guidance beside the actions for an unfinished fight.
An unfinished encounter offers Resume fight and a quiet Start another fight. When the fight is
open, use Back to setup or Back to fight. When a press also saves the encounter, use Save and
start, Save and resume, Save and return to setup, Save and return to fight or Save and start
another fight. Leave Start available for a retry after a refusal for a missing creature. Give
the reason `Pause or close the open fight first.` on the blocked Start fight control. Only an
ongoing fight blocks Start (`Encounters::open_fight`). When an ended fight needs no decision,
Start fight or Resume fight closes it first. History keeps it. The action’s hint says so.
Measure actions at their widest weight so nothing moves while the DM types. Add participants
uses an `EdgeColumn` at the right. It keeps its natural or chosen width and leaves at least one minimum pane
width for the roster. The header and the roster use the same layout decision during a drag.
Give a blocked control its reason on hover, focus and activation. Keep field errors and failed
actions visible. Show groups, then loot below the roster. Put Fight options after notes.
Keep the notes and roster columns together on a wide screen. Bound the combined width of either
editor and Lookup so the reference stays beside the finder, including after a splitter moves. In a group card, start empty
notes folded under Add notes. The frame's Add slot keeps the width of `Adding here` with its
check in every frame, so every name field ends at one edge and does not move with the Add target. Each encounter group has a frame below the roster with name,
side, members and notes. The target frame has an accent outline. The Encounters page keeps groups in one
closed section. Show the card’s Belongs to picker only when `Move to another encounter…` opens it. It searches the
encounters; the full editor uses Belongs to as well, whose open menu is as wide as its control, as Library's scope menu is. A group that no fight can offer
says so below Belongs to as a warning `small_message`, not as muted field help.

### Groups and changes

The group row menu offers Edit group, Duplicate and Delete group. Duplicate gives the copy its own
file, free name and Undo. A member’s Duplicate copies its count and changes to a separate row.
Undo takes back the whole copy, including its count, in either editor. Undo move returns only the moved row to its old neighbours. An addition to an encounter group names the destination group.

The members column keeps the scroll bar's lane whether or not the bar shows, so no field or
action moves when a long list starts to scroll. The group editor shares the encounter toolbar, editable title and save state.
End the toolbar with Save group. Keep the save state, Discard and any missing member
or file warning visible. A blocked control gives its own reason. A group draft that Save's check refuses says `Invalid`, changed
or not, in the tone of its cause, and Save group is not primary: the error tone for a member's change that cannot
stand, the warning tone for a thing that is gone (a creature this campaign cannot find, a deleted encounter; R41).
The cause's own words (under Belongs to, on the member's row, beside Save, in the footer) take the same tone, from
the same diagnosis value.
A new group that lacks a required part (a name, a side, a creature) says `New` with no fault tone, and Save waits
with its reason; a saved group that an edit left without one says `Invalid` in the warning tone (R37). The
draft's origin, new or saved, is its own fact (`DraftOrigin`): it changes at the first save and Discard restores
it with the text, so an empty list alone never says `New`;
the check runs when the draft, the campaign's read or the open group changes, never on an unchanged frame. The fault
shows at its own place: on the member's row, in the one member-fault form with its name and line
(`Cinder Wolf · line 14: Maximum HP would become −28. It must be 1 or more.`), or beside Save; a fault with no
place of its own is Save's reason in the footer. The group name field and Belongs to end at one edge: the column's edge, or
`FORM_WIDTH` when that comes first by at least `XL`. So the edges are the same or clearly apart. In an
encounter's group frame, the name starts at the frame's left edge and ends at `FORM_WIDTH` or before its
actions. Keep each member’s latest action with that member in its group. Removing a member shows
`Removed <name>.` and `Undo remove <name>` in the footer. Undo restores its place, count and changes
and keeps other draft edits. If a creature disappears, name it from the last read in the row and its
repair. When creating a shared group from a fight, use a free name, numbering it if needed.

A group opened from **Plan** takes the place of the plan rows.
Plan summaries start directly below name and action, without an extra item gap,
and extend to the menu slot. Order summary parts as side,
member count, XP, Changed, members. Shorten members first, with full text on hover. Member counts and XP use
one dot-separated line. Members and XP share one heading. Keep a member summary below search when there are
members, also in compact editors. Put Count at the left of each member’s name and stats. Keep Edit and the
menu together at the right. Changes stay on one line, such as `Changed · 1 to add by hand`,
until opened. Empty frames use one muted line, no zero count or duplicate search summary. Empty groups block
Save group with `Add a creature first.`; the save row says `New` for a new group and `Invalid` for a saved one.

A change form (group member or roster slot) has one right edge: Display name, Note, the Other effect field with its
Add, and the Loot field end at one x. The loot actions sit above the field. The press that opens the form puts the keyboard in Display
name with its words selected. Switching forms keeps the pressed row in place.
Show the side first, then display name and stats. Keep the full display name in the draft and ask for a shorter name above 120 characters. Give Same the inherited number where known. Start Set to and Starting HP at the effective value. If a stat has no usable value, start Set to empty and require a value before saving. Keep the
same field while the DM types. Escape closes the form and keeps unfinished input in the draft.
For Add, offer Same as the way to remove the change. A zero amount cannot be saved.
Set to accepts zero when the stat allows it.
Show a changed value’s preview below its stepper. Replace the row’s Edit button with Done
and omit Edit from its menu while open. Escape in the form closes it as Done does.
Keep an unfinished Count, Starting HP or Temp HP with its row through a move or restart.
Update XP as valid counts are typed. Save and starting a new fight wait for correction.

Groups has one level of headings: For any encounter, each encounter, then Encounter deleted. A heading after a
group has `M` more room above it than below it, so it reads as the start of its groups. Rows keep Edit
and a Delete group menu action with Undo. Planned groups use Remove from plan and `Undo remove <name>`. Remove isolated
plan links and retain words inside sentences.

When the encounter editor opens, read only the groups that belong to this encounter. If a file is
missing, unreadable or now belongs to another group or encounter, name the file in the footer. Keep the
other groups editable. Before saving, check the changed groups for moved files and copies.

In the encounter editor, `Belongs to`, `Move to another encounter…` and
`Make available to any encounter` change a group's owner on Save. Until then keep the card
editable under `Moving on save`. If the group was the Add target, send new additions and drops
to the roster until the DM selects `Add here` again.
Name the destination in the footer. For encounters with the same name, keep the picker's
folder, file or `Not saved yet` in both the footer and the closed field.
Undo move restores only that group's previous owner
and keeps edits to its members and notes. A later move or removal of that group, a reload of its
file or Save ends its Undo. `Delete group` is a separate action.

Arrivals reserves one Add slot as wide as the widest Add label in the panel. Arrivals shares one group block, at
the pane's left edge: as wide as the widest group heading (its name, then its facts with the widest join status it
can show, so a join widens nothing), or member summary with its Initiative and Add, and no wider than
`LIST_MEASURE`. Each group's Initiative and Add block ends at that block's right edge, so every
Initiative field shares one left edge and every Add one right edge; the member summary takes the rest. A group's
faults and their repair links may use the list's width (`LIST_MEASURE`), so a link stays on its fault's line. List, editor and Arrivals resolve the same joining members and XP. Partial groups say `1 of 3 can join · XP 50 · Will add: 1 × Goblin Warrior`; XP covers joining members only; `+ unknown` means a joining member lacks XP. Flagged list rows retain member summaries and Edit.
Flagged members name their line, with a file line (path, Edit in Obsidian, Show file), Edit and a Remove member row menu
aligned with other actions. Show Count once, in the action row; retain `Count not read` in a faulty stat summary. Put each repair link at the end of its own member fault, without repeating the link words in the sentence. Edit opens the normal change form with readable values, unread text, reason and
example. Done keeps name and note; Remove has Undo. Groups, Arrivals and plan state how many can join and name
each creature needing repair with its cause, in the roster row's form: `Scout (as Goblin Warrior) · line 15: The change
"HP lots" was not read.` (shown name, base creature when different, source line, cause). One function
(`groups::member_fault`) builds every member fault in this form: a missing creature (`Unknown creature · line 13: Not in
this campaign’s packages.`), an invalid change, an unread row, a member with no maximum HP or a D&D Beyond sheet, in
the list, the editor, the plan and Arrivals. Save's own check names the member the same way without a line, since a
draft's lines can move. The example (`Use a number,
such as HP +5.`) belongs to the group editor's warning, not to these summaries.
In the plan, each
such member is its typed fault in a compact `BodyMessage` (the size of a row's message, its tone from the
fault) below the row's summary, with Edit group in the row's action column. Readable members can
still join. While a fight is open, a group that some members can join keeps `Add to fight…` in its action column and
puts `Edit group` in its row menu; a group none of whose members can join keeps `Edit group` there, because Arrivals
could add nothing. Changed summaries also name the base creature. Wrap between members, never inside names; a member
wider than its line breaks first before its `(as …)`, then at its own spaces, never inside a word, and `(line 15)`
stays whole. When no member can join, the summary ends at the count (`Enemies · 0 of 1 can join`): no XP and no
`Will add: none`. `Will add:` stays on a line with its first member whenever the two fit one line. The editor's members heading says how many can join when not all can (`Members 3 · 2 can join ·
XP 100`).

Every change field shows printed value and result, including changes added by hand. Editors, run cards and
fault details share that preview. An invalid stat names only the limit crossed: `Maximum HP would become -28.
It must be 1 or more.` Give an upper limit only when exceeded. In a change form, that error is a `small_message`
directly below its own field, at the field's left edge, and the preview beside the field takes the error icon and
colour; only a fault that no field explains (a value a linked sheet decides) stays at the top of the form. Done closes
the form and returns to its row. Change forms use the run's condition grid. The grid, its Other effect field and Add
stay within `FORM_WIDTH` at the pane's left edge, in the run and in Starting conditions. Both use one helper,
`conditions_grid`. Each column has a fixed width: its longest choice in the selected (bordered) form, measured once per
font size. Columns are `S` apart, so they sit near each other in a wide pane, and turning a condition on or off never
moves another toggle. Other effects use the run's
function: the `Other effects` label, each effect in Body text with its row menu, and the `Other effect…` field. Attack and damage changes sit below the affected action, with `XS`
above and `L` below. Changed Speed uses stat-table label and value columns.

### Loot lists

One editor holds the encounter’s loot and each creature’s loot in Changes. Each row starts with a quantity.
An unfinished quantity stays with its row through focus changes and recovery. Show its valid range
and the last accepted value. Escape restores that value. Save keeps the last accepted quantity and
writes other edits. An invalid roll count blocks that roll.
Ordinary words edit in place. A unique item name opens its entry in Lookup. An explicit link keeps its own
target, even when another item has the same name. The row menu edits a linked description or removes a row.
Each list keeps Undo for its last addition, replacement or removal until its lines change or the draft
is read again. A fresh read starts with the picker closed, even if the item text stayed the same. A quantity above
one is part of the words (`2× A pearl`) or the visible name of a wiki link. The target stays intact.

The selected encounter and group show prepared loot in the detail pane. Item names open the same source
in Lookup as they do in the editor and the fight. A pending roll shows the table and count.
When search has its own pane, the encounter’s item and table pickers take the place of Add participants.
Keep the quick field in place as a disabled copy while the picker is beside the list.
Report the encounter’s loot changes with Undo in the editor footer. A member’s receipt stays beside
its list. Show the source next to a linked item, omitting the main source. Participants restores the search. If the panes stack or the
creature editor occupies the second column, the picker opens below the list. A creature’s own loot
stays in Changes.

Each loot list keeps one search, its roll preview and its last Undo with the draft. Undo discard
restores that draft. A roll preview alone lets the DM leave. Keep the preview for that encounter through a close
or restart. If a replacement’s original list changed, offer the result as new loot for review. Editing a description
keeps its quantity, including while the description is empty.

The quick field and `Add item` share the description. Keep its exact words in the local draft
until the DM adds the item or clears the field. Recovery adds no reward. `Review roll` and
`Review item` reopen a pending choice hidden by the other pane. Offer `Clear roll` even before
the first roll. It leaves the item alone. `Clear` in `Add item` leaves the roll alone.

The quick field takes a description on Enter. Suggestions under it show roll tables, then items.
A leading `Roll` in this field limits suggestions to tables. In `Roll on a table`, the search reads only
table keys. An initial x in a table key is part of the name. Up and
Down choose a suggestion, Enter or a click adds it, and Escape lets go of a choice before clearing the words.
Keep the active choice in view. A table or replacement search also takes arrows and Enter.
Omit the pager for one page. Choosing a different table keeps the current preview until a table
is selected. Cancel restores the preview and its rolled results.
`Add item` opens the item search with a quantity and a Rarity menu. It searches only the campaign’s usable items. A name that starts with “Roll” stays an item name.
The name opens the source. Add or Enter adds the selected link, initially the first match.
Add as text uses the words in the field. Keep Qty in view and apply it even in quick entry.
Keep a rejected quantity with the description through a restart. Block adding the item until
the DM corrects the quantity or presses Escape in the field. The table picker stays available.
Item, table and outcome pages show more rows in a taller pane.

`Roll on a table` finds the campaign’s marked roll tables by key. Choose a table to see its file, dice and possible
results. `Roll now` tries the table on separate dice. Use the dice icon for rerolls.
Reducing the count hides the extra results until the DM raises it again. Draw only missing
results. Accept only the results shown. A rejected count keeps the preview and the typed words
through a restart. It blocks rolling, adding results and saving the roll for play until corrected.
The DM can reroll one result or all of them, clear the
preview, add its results, or save the rolls for play. A deferred roll shows its count, table and dice. Its
table button changes the choice, and `Roll now` previews a replacement. The draft changes only on acceptance.
Keep the replacement with its row through pane changes, recovery and edits to other rows.
Changing or removing that roll ends the preview. Finish or clear a pending roll before starting another.
A missing or faulty table says why it cannot roll. A creature's list
refuses `;`, with the reason beside the field. Its Changes link stays one word, `Loot`, and names any key with no
table. In a run, a standing creature's card has one muted `Loot · …` line, and the list opens at 0 HP. A note link opens its item in Lookup from both the card and the results, including links rolled
on a table. Each occurrence has its own keyboard target. A result
replaces its Roll button: the found thing first, then muted `<key> · <values> on <dice>`. A count of rolls on screen
uses the roster's form, `2 × gems`, with a blank on each side of `×`; the saved line keeps `Roll 2× gems`. The ended view puts
Final state first, so the whole party's HP is in view, then `L`, then `Loot`, counts of ready lines, their rolls and lines that need a table,
secondary `Roll all` and quiet `Copy loot` on one line when they fit. Actions can wrap beside Lookup.
For a missing or invalid table, block its `Roll` on the card and in the ended view. Give the reason
beside the line. Skip that table in `Roll all`.
Keep the session destination and `Add rewards` together below the actions and above the lists.
Keep this row and `Copy rewards` for an XP-only fight. When the Timeline event has no session,
`Open in Timeline` opens that event to assign it.
If the event is missing, suggest copying the rewards into a session note.
One line can call for several rolls. Undo counts the actual rolls. Show `No outcome recorded` in Results and History for a blank field. The Log records only the ending round in that case. Keep any typed outcome, including `Undecided`.
Block Copy loot when there is no eligible loot. Keep the clipboard intact.
`Copy loot` copies what `Add rewards` writes
(`rewards::reward_holders`): the encounter's loot, each creature's at 0 HP, and of each standing creature only the
results of the lines the DM rolled. Mark each included roll. Explain that the creature keeps its other items and unrolled lines.
Under the outcome, the ended view shows the XP available to add to the session note,
from the same rewards (`Rewards::xp_words`): a creature whose XP is not known is named, with no award to enter.

Run settings put Roll NPC initiative help directly below its dropdown, before the tie checkbox: `Run setup
starts with this choice. You can change it there for one roll. Groups that arrive later use it too.`

## The live run

### Roster and setup

Keep the rule below the column labels. Let the aligned values separate ordinary rows.
Use regular type for names and numbers. Give the current turn a medium name and bold HP.
Use bold HP for damaged, bloodied and zero HP in the HP column and on the card. Narrow setup
keeps HP in the detail line with AC and the HP state. Reserve the width of the heavier
name so the columns stay in place when the turn changes. A selection alone never marks a turn.

In live play, keep initiative, the side and portrait, name, AC, passive Perception (PP), HP and conditions
in aligned columns. Show the printed perception value or an em dash. When all values are unknown, or most are unknown
on a dense, narrow roster, give the space to names until the HIT column is needed. Keep the
known values in each row’s description.
Keep the movement speeds on the creature's card. A blue row and a star at initiative mark the current turn.
A chevron marks the next turn. The selection has its own inset mark and fill. When both coincide, keep
the star and blue fill. Use the same columns at every row height. Keep a copy number or tag when shortening
a name. Hover and accessibility give its full name.

Show current and maximum HP above a thin bar. Temporary HP has a shield, its own number and a distinct
segment attached to the bar. Use the same HP display on the card. While several rows are targets, the check
or ½ replaces the side and portrait. A save total belongs with the row's results. Keep AC in its column.

Use one row height and one set of columns for the whole roster. Below 760 px of usable width,
put states under the name when all rows fit at 52 px. Below 560 px, keep that layout for fewer
than ten participants even when it scrolls. Otherwise move states beside HP and let compact rows
shrink to 28 px. From 560 px, a separate conditions column reserves 148 px for a duration and count.
Only a name with its tag that needs the space can take up to 20 px of this. Keep the HP column intact.
When the conditions column has two lines, use both before folding words. A roll result
takes the second line when present. Keep the health icon when its word gives way. Fit the first condition and
count the rest. Keep Absent visible even on a crowded row. Prefer an open conflict, a concentration
save, missing initiative or a counter over secondary details. Give a condition or its clickable
count space before routine sync text. Keep all conditions in the hover and accessible name.
An armed action marks its actor in the portrait slot, separate from the turn star. During an attack, put the chance to hit in the PP column under HIT
so the conditions stay in place. Fit roll results beside or below the state words within the row.
Keep each target in place while aiming, applying conditions and rolling. Give the whole fight
one sync control in the live header or beside Add to fight… in Setup. Keep sheet failures and conflicts
visible until resolved. Fit a short fight to the available height and reduce the padding as the fight grows.
When it no longer fits, scroll the roster independently of the card. Build only nearby rows.
Give the live card the usual side panel width by default. In setup and live play, limit the wide
name column to 432 px (24 times the regular name size). This keeps AC, PP and HP near the name
even on a full 4K screen. Give the remaining room to conditions in play.
Limit the roster and card together to two large roster widths plus the usual maximum card width
(2,080 px). The DM can still drag the splitter and keep the card width.
In live play, show Recent log beside the card as soon as a large roster, the card at its
chosen width and a third pane of at least 340 px fit with their gutters. Give the roster more
space up to the combined limit, then widen the log.
Show up to a screenful of entries, newest first. Keep this column at most 560 px wide for reading.
The header’s Log and Prep tabs open their full views in that column while the card stays in place.
Close Log or Prep to return to Recent log.
Keep the full Log’s scroll position separate from Recent log.
In setup, show Prep beside the selected sheet or stat block once a full roster and two reading panes fit.
Log uses the same space as Prep. Selecting another row keeps the extra pane in place.

Setup reserves initiative, Here and menu columns on the name line, centred on initiative. Only NPC rows
reserve Roll before initiative. Party names use that room and all initiative fields stay aligned.
On narrow NPC rows, Roll supplies the gap after the name. Keep the following slots fixed from
the first roll. Up and down each take one square Read control, with unused directions empty.
Allow 28 px for place below 100 participants and 36 px otherwise. Give Here 88 px and More
one square Read control. Rows use the height of their name line (at least a Scan control),
their Small detail line, and an XS gap.
Do not add the live roster's minimum height to setup rows. Setup retains its first
condition and counts the rest when needed. The detail line says `Shared roll` when several
present participants share the same roll. Only equal totals across independent rolls warn as ties.
Keep the count on the ready line. Arrows still work inside shared rolls. Apply the campaign’s rule for
ties after each change and when combat begins.

Setup shows the participant count and an INITIATIVE heading above labelled number fields.
When the list has at least the full large roster width, use the live AC, PP and HP columns,
including temporary HP. In a smaller space, HP and AC move under the name and PP stays on the card.

A checked `Here` box marks a participant present. Only present participants receive ordinals.
Show them after the initiative fields once all present rows have totals. Typing keeps the rows
in place. The ready line names who goes first. Show tied names in turn order in neutral text.
Moving either way changes this order without moving the entry fields. A double-click on Start round 1 starts the fight once.
A fresh press on Next turn and its repeats each advance one turn. When nobody is here, it tells the DM to mark
someone present. The button and the ready line use one check. Put Undo and Redo beside Add to fight below this line. Let the actions wrap
as a group when space is short. Setup names its Undo action. Unread-row warnings sit below the setup header, in the notice place.
Each setup row that came from an unread line marks it first on its detail line, in the warning tone: `⚠ Line 20 not
read`. Their file actions follow on the same line when they fit. Start round 1 says `Fix the unread row first.` below its blocked button; the
row menu opens Correct. Open each row’s menu with its button, a right-click or Shift+F10.
Show NPC and the three initiative roll modes as checked choices in that menu. `Heal` opens Correct with the keyboard in its `Heal` field: in
setup only, Correct HP has `Heal`, an amount and a `Heal` button, for a heal before combat (a short rest). Enter or the
button heals by the run's one heal step (`Run::heal_in_setup`), up to the maximum, as one Undo step. One check
(`Run::setup_heal`) decides for both: it reads the words with Amount's reader as a heal, so words it cannot read
(`1.5`), a number that is not above 0, or a row at full HP heal nothing, the button says why, and Enter puts the reason
in the footer. The field keeps the words as typed. The amount belongs to its row, by its key. Shift+F10 or Menu
opens the focused row's setup menu, even if another participant's sheet is still selected. `Tag` opens Correct with the keyboard
in its `Tag` field (in setup and in combat): Enter or `Set tag` sets a short tag (at most 16 characters) by one step,
and empty words take it away. The roster shows the tag after the name (`start::shown_name`, which the plan measures),
and a setup row's detail line says `Tag: …`. An NPC row's menu then has `Every row of this creature`: `Roll
initiative` or `Initiative score (11)`, and `Average HP (33)` or `Rolled HP (4d8 + 4)`, each checked when it is the
row's choice. A choice is one step for every NPC row of that stat block (`start::creature_rows`), each by its own; one check gives a
blocked choice its reason (no bonus, no HP dice, an encounter that sets the maximum HP). The detail line says
`Initiative score` or `Rolled HP` when the row is not on the default. Unread-row notices use compact message type and the unused ready-line space
so the roster keeps its height. Overflow uses the live list's band and counts hidden missing initiatives and ties.

A made-up creature shows current and maximum HP and typed initiative as a total, without printed values, in the
stat block's three columns, so the trio keeps its place from one selected row to the next. A
side of its own keeps its word on live rows. Setup and live play share side, HP, temporary HP and AC parts.
The live row menu always offers Conditions, Correct, Tag, concentration and Mark absent or
Mark present after any roll choices. The selected card names the participant’s side and offers
Conditions and Correct directly. Keep either panel open as the selection or turn changes.
Opening Correct, Tag or a row’s change count leaves the HP targets and Amount intact.
Name the participant in Correct when the HP target is someone else. Opening Correct leaves sync unchanged. Show Current HP once and name the linked D&D Beyond sheet
there. Align local and linked corrections and the initiative total with the HP values.
Offer Clear only where HP may be unknown. Use Set for an unknown value. In Setup, keep
a link with the conflict count above the scrolling list. Give each conflict one pair of choices.
Name the person and the values on each choice. `Sync party` and `Stop sync`
apply to all linked participants in this fight. If the fight has sync on while disconnected,
show `Sync on · Not connected` or `Sync offline` in a short space. Keep both `Connect D&D Beyond` and `Stop sync` available.
The setup header, live header and strip open Correct for the participant with a sync error.
During sync review, set an armed action aside. Resume restores its targets and rulings
only on the same turn with the participants still present. It never rolls or applies damage.
Undo turn follows the restored participant until the DM chooses another row.
Returning focus to Lookup or Notes after a row action keeps pending damage. Only a prefix
typed by the DM follows a word into Notes.
Keep the encounter's starting choice for a test or flashback. An individual stop saved in a fight turns sync off for that whole fight on load.
Only the run file decides whether sync resumes. Keep the stop action available after the
fight while changes wait. A failed read, a read-only sheet or a conflict affects only its owner.

### Header and selected participant

Setup, play and results share a line above the title. Start with View encounters and the encounter
name. View encounters keeps the fight open. Omit the back arrow. During play, put live rolls before
the save word when connected. Align the save word, any copy number and the Log and Prep tabs with
the right edge. Pause and Close return to the page that opened the fight.

Use a quiet first action to leave the fight in every phase. In setup, put Close fight before
Add to fight… and party sync. In play, put the current turn on the left and Round and Next turn on
the right. The toolbar below starts with Pause fight and End fight…, then Add to fight… and party
sync. In results, put Close fight before the title. Keep the notice line below the live toolbar
at every width. Fit the next participant’s name after a turn reminder when both fit and no state
notice takes priority. Keep Undo and Redo on the right.
When the turn heading does not fit, drop `’s turn` before shortening the name. When the name at its least size
does not fit beside Next turn, Next turn gives up its `N` key letter and the letter's room before the name is cut
(R22; the Keys list keeps N). A companion rule of R22: the letter shows only while every name of the roster (absent
participants too) fits whole beside it, so pressing Next turn never brings or takes the letter, and no control moves
under the pointer. Its cost: one long name hides `N` for the whole roster at that width. This decision counts the
round as at least three of the widest digits, so round 9 → 10 and 99 → 100 move nothing; from round 1000 the letter
may change once (the named overflow). A roster edit (a join, a rename, a copy, their Undo) may change the letter on
the next draw. With Lookup open the letter and its room are gone. Below the run list's kept width (454 px), where
not even the name's first letter and its copy mark fit, the heading paints that least form clipped.
`design::TurnHeading` owns this line.
Keep the final copy number, such as `Cinder… 1`. Hover and accessibility keep the full name.
The notice line keeps a result icon and notice at the left and Undo and Redo at the right.
Keep Redo visible but blocked without a step in setup and live play. Keep the `S` gap after Undo
so repeated clicks cannot land on Redo. Show Ctrl+Z where that key works and fits. In Amount,
show U for fight Undo when letters belong to the fight. Ctrl+Z edits the field. Measure
the notice first and leave `L` before Undo. Keep the word `Undo`. Shorten its target before
dropping the next name. A state notice stays whole. Beside one, keep a shortened target while
one fits, such as `Undo: 3 damage to Brannoch…`: a sheet's step drops `D&D Beyond` before its name
(`Undo: HP for Brannoch…`), then Undo drops its key hint. A sheet-change notice that leaves no room
for that target goes below the roster. When no shortened target fits, Undo shows its step without the target:
`Undo: 8 damage × 3` for a step on several rows (its count stays after `×`, so it is never read as a copy
number; `participants` and the half count go),
`Undo: exhaustion 0 → 3` or `Undo: initiative` for one row. Undo shows `Undo` alone only when not even that fits. A name
is never cut to only `…` and its copy number; retain copy numbers, action words, amounts and condition
directions. The target shortens by whole words and keeps the part that tells two rows apart: its copy number or
letter (`Cinder… 2`), else its last word; a short form that another row's name also gives is not used. When no
such form fits, the target goes. One function makes every Undo label of the run, in the live, ended and setup
header (`undo_forms`), from the step's parts: the step keeps the row (or loot table) that its name names, as it
made the name, so the target is never searched for in the label's words. A step read from the run file names the one
row it changed. The file omits the loot table, so a reopened loot step that does not fit shows `Undo`.
Hover and accessibility keep the full action. Empty history says Nothing to undo before
blocked Undo on setup and live screens. A run file from before Undo steps were saved says Nothing to undo since
reopening, and a file whose steps could not be read says so. A narrow slot uses
Nothing to undo with full hover and accessible text. Every Undo of a step (the header's and the ended view's,
`U`, Ctrl+Z, a footer result's, the encounter tile's) first checks the run's file: only while it holds the
bytes the run last wrote or read is the run without the step written whole, and only then does the step leave
the roster. Each Undo step keeps the file's bytes from before it (`Before`, beside the step in the history; the steps
that saw one file share one copy). They are exact only when the file held the run whole as the step was kept,
and a change that is not a step (a roll, a setting, a Prep, a sheet's update) or the memory cap marks them
`Rebuilt` when it happens. Exact bytes go back as they are, so fields Splat does not read and a sync tool's
form stay; otherwise, and for a reopened run's steps, the run is written as Splat saves it. A step that a push
dropped at the 100-step limit rides with that push and comes back with its Undo. Otherwise Undo changes nothing and the run's footer says so: `Nothing was undone for add Frightened
on Ember Cultist. The run file changed on disk. Choose how to keep this run first.`, with the changed file's choices. Show the same file problem once in the footer and use
the same reason on the tile, the strip and at close. If Splat could not put the other file back, name both
files wherever the problem appears. A successful write ends the conflict and starts automatic saving again.
Invalid input alone does not change the save status. Redo (`Run::redo`, Ctrl+Shift+Z, and a secondary `Redo` with the `REDO` icon after the
header's Undo, named `Redo: <step>` when available) puts back the step Undo took last,
with the exact state and dice and the file's bytes as they held the step, by the same file check (`Nothing was
redone for …`). Undo and Redo are one state
machine (`Redo`, `Run::travelled`): a new step, a roll or any new Log line since, a sheet's change of the steps, and
the Undo of an ending or of a planned group's add end it. Redo lasts the session and is not saved. Sheet updates
name whose sheet changed; only sheet reads
say sheet changed. Sync-panel choices stay in Log and Undo.

Keep conflicts and recording warnings visible. Reserve the pinned reminder count before the
Undo description and next name. Press it for the full list, including effects on other participants.
When everyone is absent, clear the active turn, show how to mark someone present and block Next turn here and on the strip.
Silence and short sync state
stay together when space is tight. Open Settings loses its link before either state loses its word. Keep recording silence visible even with party sync off. A link after a notice's words (`Review`, `Open Settings`)
starts `S` after them, and the fit counts that gap. If the Undo target cannot fit, show `Undo` and keep
its full target in hover and accessibility. An empty Undo can omit its adjacent reason when it cannot fit;
the control keeps that reason on hover, on keyboard focus and in its accessible description. Empty
Undo leaves room for the next name. Sheet notices fit after conflict with Log and Dismiss when
possible; shorten to character name and first changed value, with full text in hover and Log. When the update removed
Undo steps, the notice ends with their count (`Brannoch Vale: HP 49 → 46 · 1 Undo step removed`) in every form, in the
header and below the roster; the Log names each. Otherwise show
once below the roster, keeping Undo visible. Sheet-change notices use `small_message`: warning icon and bar,
text-colour words. A result below the roster (`Brannoch Vale joined at 20. It acts next round.`) uses the same
`small_message` in the success tone, with the past tense Arrivals uses (`joined at`, `moved to`). Centre compact notices with their Log and Dismiss controls, in the header and below
the roster. Wrapped notices keep top alignment. Keep an `XS` gap after the icon and an `S` gap before
the bar. Include those gaps in the header measure. Stat-block errors use `small_message` in the error tone: the fault in
text colour, fitted to one line, with the full error on hover, then `Campaign → Packages` as its action after an `L`
gap: a bordered secondary button, as Arrivals offers it. The words, the button and the close icon share one centre.

Long local effects show four words and `…` (`Hexed until the hag…`), the last shown word a link to the whole effect;
a hidden count keeps its number (`2 more`, never a bare `more`); Undo keeps four when they fit. An added effect's Undo has
one form, `Undo: add effect <words>`: narrower, it keeps two effect words and its target (`Undo: add effect Wis save…
on Cinder Wolf 2`), then the target shortens by the rule above, then the target goes (`Undo: add effect Wis save…`).
Every condition and effect step names its verb: `Undo: add Frightened on Oren`, `Undo: remove Prone from Oren`. Concentration Undo says start concentration or stop concentration before
the target. Exhaustion Undo keeps both levels, such as `exhaustion 2 → 3 on Oren`. Exhaustion level uses the shared `stepper` at Scan height. One drag on the level is one Undo step, from the level where the drag started, committed when the drag ends; each − or + press is one step. At a limit the button says `Exhaustion stops at 6.` or `Exhaustion is already 0.` Hover and accessibility keep full text.

Pin the selected participant's name, side, identity and HP at the top of the card. Correct opens
and closes the corrections. Mark absent and Mark present belong to the row menu.
Show its button in the selected participant’s portrait slot unless a target mark or initiative edit is active.
Head the counter list with the participant’s name and start each spend action with the spell or counter name.
The roster and Correct each keep a separate initiative draft for each participant. Preserve both
through focus changes and recovery. Enter submits only the active field. Escape in the inline
editor discards only that draft. A rejected number stays open with `Enter a whole number.` Keep Amount,
Damage, Heal and Temp HP together. Leave both rows in place for hints, refusals and offered damage.
Put these messages and actions below the rows. Escape in Amount clears the field before changing any target.
When the card is on the current turn, Escape also brings the keyboard back from any other row.
With an unsigned amount, Enter deals damage, Shift+Enter heals and T gives temporary HP. Show
Enter on the action it takes when space allows. `+5` heals, `−7` deals damage and `=20` sets
current HP. For `=`, put `Enter sets current HP.` below the field. Show Shift+Enter in Heal's
hint only when it heals. Shift+Enter uses the same rule as Heal, so it refuses `=20` and `−7`.
Conditions opens the condition list. Arrow keys move within the grid. A first letter moves
to the next match. Space toggles the focused condition. Concentrate becomes Concentrating
while selected. The card buttons act on this participant. C, E, Shift+C and Shift+A act on the
outlined keyboard row. When it differs from the HP selection, name the recipient above the edit. Return from the list or corrections to the same participant. The stat block
or sheet scrolls between these controls and the dice. Keep a changed or missing snapshot notice visible.
When Lookup or Notes takes the side column, keep the compact actions under the roster.
Put the name, HP and Amount controls on one line and keep the second line. Ctrl+Shift+D opens Dice over this dock.
Escape returns to the earlier field without changing the note or search.
Keep a typed amount when targets change within a turn. Clear rolled damage when targets change.
Clear Amount on Next turn.
Beside Lookup or Notes a plain selection starts a fresh number. Adding or removing a target
keeps the typed amount and each remaining target’s share. Preview the damage for one remaining
half share. Show the target count and what Enter does.
Offer half marks for damage only. A refused step keeps the amount, targets and half marks.
Allow the reason to wrap across the available width. Name the participant and limit for invalid HP.

Pin Dice, Roll and the result or error of a typed expression below the reader. Show a card roll beside
the pressed number and keep its total with the participant's card. Only a damage roll offers `Apply 17 to…`.
Choose a named recipient to put that total in their empty Amount. A new roll clears a copied total and keeps a typed amount. Copying a total
never applies damage by itself. Keep the complete result in the Log and on hover. Enter in Dice keeps
the keyboard there, including after an error. Bare combat shortcuts work inside Run. A button in
Lookup, Notes or the rail must never pass a letter to combat.

### Effects and turn reminders

An effect is words that the DM pins to one row, with or without a time. With a single row selected,
`Effect` opens one field, `Effect on <name>, such as Bless 10 rounds`, that belongs to its row,
with keys only, keyed by its participant, so the row keeps its height: Enter adds and Escape clears, and both put focus in Amount; another selection or Next turn closes it, and its
words wait for that row. `E` focuses that field even during a refusal or a target hint.
The dock and Other effect in Conditions share the draft and the rule for changing
Exhaustion. Keep an invalid effect open with its reason and focus. Both fields accept `10 rounds`,
`1 minute` as 10 rounds, `on its turn`, `3 uses`,
`recharge 6`, `recharge 5–6` or `recharge 5-6` at the end; after the time, the turn that moves it: `, start of
turn`, `, end of Mara’s turn` (`until the` and `next` may stand in it; with no time it covers one turn); and
`at 20`, a reminder when the turn passes that initiative count. Anything else stays words. An official condition's
name with a time is that condition with a count, and words already on the row change their time. An effect's life
is one state machine (`effect::Time` its states, `Effect::step` its one move function): its `Clock` says whose
turn and which edge moves it. With none, rounds go down at the end of the bearer's turn and nothing else moves
by itself; a clocked count of uses comes all back, and a clocked spent recharge rolls, its words in the turn's
Log line. A creature's stat block gives its counters when it joins (`effect::from_stat_block`): legendary
actions and each `(Recharge X–Y)` on a start-of-its-turn clock, each `(N/Day)` with none. Conditions shows a counted condition’s clock by its toggle. It lists a custom
effect’s clock after its words, `Hold Person 9 · goes down at the end of Mara’s turn`, and the clock's
turn reminds of it, `Ogre: Hold Person 9`.

A row's effects never add a line or change its height: the row has the lines and the height of the same row
with each time taken away, where each effect is its plain words and an official condition with a time is that
condition. They take the conditions' place in today's order, before plain conditions; every other word keeps
its place. On the row that has the turn, an effect shown on each turn comes first, and keeps its first words
before the last plain condition folds into `1 more`. Each effect shows whole while the line has room; else the
first ones and a count of the rest, `⚑ +2`, a space after their slot with no dot; else the first one's words
shortened from their end and the count; else the count of all, `⚑ 3`; else the row shows the effects as their
plain words, as the row with no time does. A count keeps the room of its widest number (`10`) in place, so a change of
number moves no word, and the line keeps the rest of the room of its widest form (`· last round`, `· ⚠ time is up`)
after its last word, so no hole opens between the effect and what follows it and the line keeps its lines. The words
after it move only at `last round` and `time is up`, when the DM must look. Its underline stops at its last letter. Words read `Bless 9`, `Bless · last
round`, `Bless · time is up` (the `result.warning` icon, words in `text`), `Legendary actions 2 of 3`, `Fire
Breath ready`, `Fire Breath spent ⚄`. An official condition’s name and the row menu’s Read action open its rule in Lookup.
Escape returns to the same targets, shares and amount. The count is its own
target of at least `XL`: a running count or words shown on each turn open Conditions, `time is up` removes,
uses spend one (at none it stays at 0 and opens the row's menu, where `Refill` gives the uses back), a ready
recharge is marked spent and a spent one rolls 1d6: its die
shows as `Recharge d6` in the dice total’s place, named `Rolled 2 for Cinder Drake: Fire Breath`, and the run's footer and the
total's hover say `Rolled 2 for Cinder Drake: Fire Breath still spent.` until the DM's next act: any step, roll or
Undo. The row's menu (Shift+F10) has the same moves under `Counters`: `Spend one use of Legendary actions (2 of 3
left)`, `Refill Legendary actions`, `Mark Fire Breath spent`, `Roll the recharge of Fire Breath` and `Mark Fire Breath
ready`, each the same command as the press. A press on a counter or a concentration DC acts on its own row and
changes no selection, target, ½ mark or Amount. The row's
hover and accessible name hold every whole word. After damage to a row marked Conc, `Conc save DC 12` ends
its second line while that row's save is due, only in the room that the effects leave; else only in the hover and the
accessible name. The saves are the row's, saved with the run (`Participant::conc_saves`): each hit while the row
concentrates adds one, and they are made oldest first; the DC shown is the oldest, and the row menu's heading says how
many more are due (`Concentration save, DC 12, 1 more due after it`). One ends when the DM records it
from the row's menu (`Roll the save (+3)` when the stat block gives a Constitution save, then `Save made`, or `Save
failed: concentration ends`), or by a press on the DC, which rolls that save (or, with no bonus, opens the row's
menu). A failed save and the end of the row's concentration end all of them. Another row's step never ends one, and
Undo of a hit takes back the save it added. Right after the row's own `Conc` mark it says `save DC 12` (`✧ Conc · save DC 12`); the hover and
the accessible name keep `Conc save DC 12`. R27 (amended): where the DC gives way and a roll's result follows the mark, the mark reads
`✧ Conc save due`, never a bare `Conc` and never `Conc save` before a result word (`Conc Saved` reads as a save that
passed); where `due` would not keep the row's place, the row shows its DC and the result takes its own line. The roll's
result is its own block after the row's laid-out line, so the mark keeps its place in the line. In Conditions an official condition's count is on its tick, `✓ Frightened 10`, while the
grid fits its room; else it is listed under Other effects, which lists other words with their whole words. The
tab starts with the standard conditions, then Exhaustion level if needed. Group custom effects
with their entry field under Other effects. Use two flexible columns of choices where they fit. Keep
`Bless 10 rounds counts down by itself.` on the page and explain timers on hover. An
ended run shows them as words, and a click does nothing.

Rolled damage of a type keeps its parts by type with its result (an attack's badge, an armed save's damage), and
a target row whose defences name that type ends its roll words with them and the damage after them, `· Resists
fire: 6` (`Run::defence`, from `creature_filter::defences`, the one reader the filters use too; immune is 0,
resistance halves, vulnerability doubles, on the target's own share of a save). It ends with the result it reads.
Typing an amount over a save’s roll clears the defence suggestion until a new damage roll supplies the types.
For an attack, the row’s menu offers `Use 6 in Amount`. For a save, `Use 6 for this target` changes only that row.
Keep the decision when another target joins or leaves. A new damage roll or typed total clears defence choices.
A new save or change of mark clears the choice on that row. A defence with words that limit it
(`Piercing damage from magic weapons`; in a group such as `Bludgeoning, Piercing, and Slashing from nonmagical
attacks` the last words limit each piece) says them and both numbers, `· Resists piercing from magic weapons: 10 or
20`, and the menu offers `Use 10 in Amount: it holds` and `Use 20 in Amount: it does not`, never one number as fact.
The Log tab's `Copy log` (quiet, at the text edge) copies the run's name and its whole Log, oldest first, as plain text,
made at the press. Copy log and Copy loot each show Copied in the button for two seconds.
Another step, Undo or copy ends this feedback. A new Log line also ends it for Copy log.

After the state notice and sheet summary, show the current turn's reminders with a `Tone::Info`
pin and `text` words. With no state notice, shorten Undo to fit the reminders before using a
count. If even the count cannot fit, the rows still show their reminders. When a sheet summary
fits beside a conflict, reserve the reminder count
before fitting the Undo label. Keep the Undo button and the state notice visible. A conflict's name
wider than the line beside the bare Undo shortens by the header's rule for its names; the icon, `Conflict`
and Review stay.

Overflow clips above a separate page-filled band and hairline. Count rows above and below, including rows cut
by the edge, and their Conflict, 0 HP and Bloodied states. Each turn scrolls current and next rows into view.
Other pages show the encounter name and state in the strip. The return button says Back to setup,
Back to fight or Back to results. During play keep the current turn, conflict, `Undo` and secondary Next turn. Keep Next turn at the right edge and Back to fight beside it as the other actions change. The strip's
`Undo` is the run's one Undo of its newest step (`Run::undo`, as the header's), so a Next turn pressed on the
strip has the same Undo as on the Run page. It shows only while that newest step is a Next turn
(`Run::newest_is_next_turn`): the strip takes back only what it does, and another step is undone on the Run
page. A refusal shows before it in words, `Not undone:` and the run's reason, cut with `…` and whole in hover.
The strip's conflict
follows the header's rule: one link, `Sync conflict: <name>` when it fits, else `Conflict: <name>`, which opens
the conflict in the run.

Log and Prep open in the side panel. Use a separate reading column when the live view has room.
Keep the roster height and each view’s scroll position. Selecting a participant returns to their
card and leaves a separate reading column open. Next turn on the strip and on the page both
move the keyboard to the new turn and clear the previous targets. Keep Lookup beside Conditions,
Correct and Add to fight whenever both fit. A close control names the view it closes, such as Close Log or Close Correct.
Add to fight and Ctrl+G open Arrivals with the keyboard in creature search. If a creature is already
selected, go to its HP field. Selecting a combatant brings its card back and keeps the unfinished arrival.
Escape clears just the focused field in Add to fight. From an empty field it returns to the card and
focuses Amount in a live fight. The Find a group menu closes first.
In setup and play, Add to fight… has a plus icon. Use Add… when space is short.
The full accessible name stays Add to fight. In Setup keep Undo and Redo together at the right.
Give them their own line when there is too little room beside the actions. Select a name or its details to
see the sheet or stat block. Conditions and Correct stay beside it while a participant is in view.
Titles stay on one line and retain copy numbers when shortened. At zero HP, party-side participants show death-save counts and actions above the stat block or sheet.
Other participants show them only if a success or failure is already recorded, so no existing count is hidden.
Roll records the die only. The DM marks the result. Correct lets the DM set either local
count from 0 through 3, one Undo step at a time. Keep linked counts with the linked HP controls. Sheet
shows live death saves once, with correct singular and plural words. A character's sheet panel starts with its sync status and facts on one line, one blank before each `·`
(`Not connected · Last read 3 h ago · HP from this fight`). Correct has no duplicate fields; HP owns
its help, temporary HP and the death-save controls. Initiative has its own `Initiative` heading in setup (the bonus) and in live play (the total), so one
form has one grouping. Show the current total unless the field has a draft of its own.
Validate the whole signed number in each field. Leave malformed words in place with a reason
and keep the last valid total. Put `This row moves. The current turn stays.` below the initiative
field in Correct with an `S` gap.
Labels share one column, as wide as the widest label (`Initiative bonus`) and an `S` gap; blocked
initiative and DM-note commits have a short reason on its own line below the field (for initiative, below its help),
at the field's left. That line stays when the reason goes, so nothing below moves as the DM types. The death-save
counts have the slot of their widest words, so `+ Success` and `+ Failure` keep their x after each press. Place Add note beside the DM note field.
Enter and Add note add the same note and leave the keyboard in the cleared field.
Use just the field label for Tag. Offer Open in Encounters in both empty and populated
Prep when the encounter exists. Tab brings a focused link into view in every phase.

Show Changed and changes the printed stat block omits, such as Attack +1 or Speed
40 ft, with the row’s conditions. Setup shows only Changed, after the side and the numbers
(`Enemies · HP 43/43 · AC 15 · ✎ Changed`), as the encounter editor's row puts it last. If name-only shrinking is insufficient, keep the
first table bonus and more; long conditions keep those that fit and a Conditions count link. The card puts
changes at the top of its card, except AC, maximum HP and initiative bonus, which already appear in
the value trio. Add by hand comes first, in larger type on one summary line, and holds only what the run
cannot apply, such as speed. Splat's rolls include attack and damage changes: the card and the editors list them
as `in Splat’s rolls`, the tiles show the numbers rolled, and nothing tells the DM to add them again. An arriving member says `Changed
· arrived with <group>` once. Use run AC, current/maximum HP and initiative bonus, with printed values below
changed maxima or bonuses. Changes scroll with the stat block; each participant keeps its scroll position.
Paused snapshots state when they differ from the current file, subject first: `This stat block uses the copy from
the start of the fight. Cinder Wolf.md has changed.` (`This sheet …` for a character; the same subject when the file
was deleted, cannot be read or is not in the campaign), then `Read the new version`, a bordered secondary button whose
border starts at the sentence's words. The notice comes and goes with the file, so it is in the panel's message footer,
and the stat block keeps its top. It is a message: an error when the file cannot be read now, as in every other view,
else a warning. Under that notice a character's
card says only `The roster has the current values.`; without it, `Saved when this fight began. The roster has the
current values.`

### Rolls

In the live card, read the stat block as a single document. The shortcuts jump within it, and the
active section has an underline. Spending a use keeps the section and its counter in place.
Scrolling away moves the underline. Show AC, rollable initiative and movement together. Keep a movement
label with its distance. Each ability has one target for its name, score and modifier. Separate the
numbers by 6 px. Put saves, skills and printed details in a disclosure. Group the printed AC,
HP and initiative in one muted fact that wraps when space is short. Keep the printed hit dice.
Use the sheet’s gold serif headings for action groups and `Group` for spell use limits.

Press an action title to arm it. Its printed attack and damage numbers roll separately. Use the same
encounter changes for both paths. Keep the follow-up controls in view while choosing targets.
When the selected target differs from the actor, keep the target's HP controls and put
`Action by <name>` on the identity line. Name the actor again directly above their sheet or stat block.
Give the full heading on hover.
Keep the action controls above the sheet or stat block. A printed dice link stays on one line.
Show the spellcasting ability and save DC when known. Group spells by their printed frequency, in two
columns where they fit. Mark concentration. Open the printed description in place, with a link to Lookup.
Bring the opened spell into view, even after a long list. When the keyboard opens the spell,
move focus to Close. Closing returns focus to the spell name. Apply the creature’s range,
duration and component rules. Keep any other restriction with the facts for this cast.
Use the cast level for the preview and for rolls. Put the save DC or attack bonus and damage at the top.
Use Choose targets for a save and Choose a target for an attack. Arming a spell leaves
concentration and outstanding saves alone. The first roll or save ruling starts concentration.
For a physical attack with a spell that needs concentration, the target’s menu offers Record hit and Record miss.
Either starts concentration. On a linked sheet use the spell paired with the attack, even for repeated names.
If applying typed damage commits the cast, concentration and damage share one Undo. A refusal commits neither. Underline each number that rolls separately. Put the printed level
before the rules when it differs from the cast level.
When a save follows an attack on a hit or miss, show the two rolls separately in the card
and the reader. Show the save rule with Hit or miss. Give each its own targeting control in Run. Both use the same cast.
Keep the numbered shortcut on the attack.
A roll spends no uses. Each counter belongs to the participant and the printed source of the allowance.
Give alternatives that share an allowance a single control. Press the pips to spend one use.
Show spent uses as hollow pips. The refresh arrow beside them restores all uses. An extra press on an empty
allowance does nothing. Put Cast with its own spell. Keep automatic turn resets and the run's Undo.

Tab reaches every attack on a Party sheet or a linked sheet in Run. Enter and Space preview
the attack in Party or arm it in Run. Ctrl+1 through Ctrl+9 still reach the first nine in Run.

In the other readers a stat block's actions are tiles: each rules paragraph with an attack, a save DC or damage, in printed order, in a
wrapping row with `S` gaps. As many 208 px tiles as fit share a line; a tile alone on its line (the only tile, or the
last of an odd row) takes the width of a full row, so every row of tiles has one right edge, in a run and the Library.
Party uses compact tiles in wrapping rows with `XS` gaps. Where only one tile fits, a tile takes the line's width. The only tile is never wider than the reader measure.
Tiles on one line
share one height. A tile has a hairline frame with control radius:
a blue Phosphor icon (sword, shield-check, fire) in Body, the name in Body (Strong while armed), its keys in faint Small at the
right in a run (`Ctrl+1`, never a bare digit; when the name would be cut beside them, the keys give way and the hover
keeps them), then its numbers in muted Small, then, when the text says, where it lands and what a save does
(`Reach 5 ft`, `Range 80/320 ft`, `10-ft emanation · half on a success`). Numbers and that line wrap; they are never
cut. The rules paragraph shows on hover and on keyboard focus, and it is the tile's accessible description. Hover
draws the frame in the focus colour. In a run a tile shows the numbers Splat rolls, with the run's attack and damage
changes in them; its hover adds the printed numbers. The Spellcasting paragraph stays prose. Each of its list lines
(`At Will: Druidcraft, Light`) is its label in muted Small (`At Will`, `2/Day Each`) over a row of tiles, one for each
spell, in printed order. A spell with an attack or a damaging save is an action tile: the caster's attack bonus
(`+6 to hit with spell attacks`) or spell save DC, the damage of a hit or a failed save at the level the list casts it
(`Guiding Bolt (level 2 version)`), then the spell's level, casting time, range, `Concentration` and
`half on a success`. It arms and rolls as any action tile does, and its number follows the stat block's own actions.
Resolve the spell from the creature's references, including its spellcasting profile, before
looking up a matching name. Different sources can contain spells of the same name. Keep explicit links to each source.
A name in the text adds no extra link to a different source when a reference already selects the spell.
If two lists name the same spell, their tiles have separate numbers. A reload that shifts the numbers keeps an armed
spell on its own tile. Its right-click menu ends with `Read <spell>`,
which opens the spell. In a reference reader, pressing the name always opens the spell.
Put a separate `Preview roll` under the name for each effect, including damage on hit or miss.
A reference preview rolls damage for a save. If there is no damage, show the save DC
and open the spell on a press. Label a roll made from a reference tile `Preview`, including beside an active fight.
For a spell with neither, show level, casting time and range. A spell tile shows its card on hover or keyboard focus. Hide the card when the same description is open in the fight or on the sheet. A list name
that no entry matches is on a muted `Not found in this content:` line under its row. A spell that the entry gives or
its words name, but that no list shows, goes on a muted `Spell descriptions:` line after the lists. Identify each broken reference by key or ID and give its reason. A paragraph of its
own that casts spells by name (`Dread Shout. The wight casts Fear, using ...`) keeps its words, with a row of the same
spell tiles under them, from its own spell save DC or else Spellcasting's; in a run they follow in printed order.
When an action casts a spell twice and lets the DM replace one cast, show the spell once, then each
replacement in order. Use the action’s own spell references first. Keep the recharge on the action.
An action's numbered items (`1. Frost Ray. Dexterity Saving Throw: DC 13 ...`) are tiles of their own. Damage with no
dice (`Hit: 1 Piercing damage`) and a type to choose (`Necrotic or Radiant damage`) show as printed. A character's
Actions page shows its
attacks as tiles, with the reach or range its sheet gives (`Reach 5 ft`, `Range 120 ft`).

In a run, arming an action changes its icon to a crosshair. The panel stays on the actor.
Use the same place above a sheet and a stat block for the next step and the controls.
Reserve two lines for the hint, one for the actor and target help, and the width of
`Reroll damage` for the first roll. Only show action instructions when there are actions in view.
Say that a click on an underlined number rolls it separately. Keep save DCs as plain text.
If an action has a separate save, give it its own targeting link.
Keep the buttons still as the results change. Give advantage or disadvantage once in the hint.
When Lookup or Notes takes Escape, point to Stop instead. Put the actions on their own line.
`Roll damage` is secondary. Use quiet buttons for `Half on save`, `Roll for them` and `Stop` (last).
Put these actions in `button::line`. Show a rolled save immediately as `Saved (15)` or
`Failed (4)`. For attacks, show the chance to hit on each possible target (`51% to hit`), then the
result against it, a plain comparison with no hit or miss verdict (`17 vs AC 13 · 10 damage`). A natural 20
fills Amount. A natural 1 leaves it empty. For other rolls, fill Amount only when the total
meets a known AC. Otherwise explain the reason and let the DM decide whether to use the damage.
Show `<1%` and `>99%` when rounding would imply certainty. Use Shift+F10 to repeat an
attack on the same target. Enter alone cannot repeat it. The row says `if it hits, 10 damage`
so the condition survives a cut. The card offers a secondary button `10 damage if it hits`
that I also presses, which puts the damage in Amount. The offer is the attacked participant's, one state with one
move function (`Run::move_offer`): a step, a roll, an Undo, a disarm, any change of target or half, another selection
and the first edit of Amount end it, and it never comes back. It can be taken only while that participant is the one
target. Use the same room for conditions and results on every row. Fit the result beside
conditions, or below them when the row already has room for both. Keep every target in
place through the roll. Give the whole result and dice on hover and in its accessible name.

While a save is armed, Space or a click adds or removes any target, including the caster
and the last target. A modifier changes a new target’s roll. Reroll from the row menu.
Use the same participants for the count, rolls, preview, damage and Undo. Distinguish
half damage, no damage and a rule that needs a decision. Show `Save needed` for a player
or a creature without a modifier. The row menu can record success or failure and set
full or zero damage. Wait for a decision before applying damage to the group.
A new save resets only that row’s mark. Name the save in each menu choice’s accessible label.
Zero damage needs no current HP. For a blocked share, name the participant.

After `Roll damage`, label the next roll `Reroll damage`. Keep the marks on a damage reroll.
The DM can change any mark by clicking it or pressing H on that row. For a group,
put the H hint by Amount. Beside Notes or Lookup, direct the DM to the mark instead.
Show the target count and what Enter does once, with the save. Keep them by Amount
when another panel hides the save.
`Half on save`
restores the marks for both rolled and manually recorded saves. Say how many successful saves still take full damage.
For one target, show its share of a roll in Amount. Typing a replacement clears a half mark. A no-damage ruling stays until the DM changes it.
For several targets, Amount is the full amount before each row’s mark. If one target remains,
keep a typed total and show the damage after its mark. H uses the latest number the DM typed.
Show the exact result on
each row (`Saved · 1 damage (half)`, `Failed · 3 damage`) and keep it afterward.
Wait for Apply or Enter to change HP. Applying the damage finishes the save, clears the
save totals and returns to the caster. Undo of that step arms the
save again as it stood, with its saves, its damage in Amount and its results. Outside a run a tile previews, and its
totals show in Strong under the tiles, with a muted `·` between parts (`11 to hit · 5 damage: 4 piercing, 1 fire`), as
in a run. A narrow line moves the `·` to the next line with the part after it.

When Lookup or Notes takes the card's place, show the actor’s name and tag beside the armed action.
Keep this heading, the hint and follow-up controls above Amount. Fit Stop and the player's optional
Roll for them beside the name and a short instruction on one line. Keep the full instruction on hover.
When no action is armed, use one line of secondary Read buttons with the run's
changes in their numbers (`Dagger +6`, `Fire Bolt +7`). The line keeps an `XS` gap above the dock, and its first button
starts at the dock's content edge, where Amount starts. A button shows whole or not at all. The actions with no room
go in a `menu_button` at the line's end (`+1 action`). Its menu lists each by name with its `Ctrl+3` number, and a click
arms it while Lookup stays open.

A right-click on a tile, on a number that rolls a d20, or on a target row while an action is armed opens a quiet menu
(Read density): `Roll`, `Roll with advantage`, `Roll with disadvantage`, and inspiration's line when the campaign's rule
and the character allow it. Every such menu opens under its tile, number or row, so what it is about stays in view,
and stays inside its pane: a tile's menu is the tile's width, so it never crosses the panel's splitter.
Each of its sections has a heading in muted Small with what it rolls: `Bite` or `Dexterity save` for a tile or a
number, `Bite against Cinder Wolf 2` for a row, then `Inspiration: reroll one die` with a line for each die (`4 on the
d20`); its choices start at the heading's words. A damage question opens there too: the condition in Small, wrapped at
320 px and left aligned (never justified), said as a statement without the rule's `if` and ending in a colon (`The
cultist moved 10+ feet straight toward the target immediately before the hit:`), then `Yes · …`, `No · …` and
`Cancel`, starting at the condition's words. Headings in these menus are left aligned too.

Every such menu opens from the keyboard as well (a page list's row menu too, `kit::Keys`): Shift+F10 on the focused tile, number or row, or a screen reader's
`show context menu`, opens it with the focus on its first choice, and the focus goes back to its owner when it
closes. The Menu key does the same where the toolkit passes it on. Hover on a roll says
`Right-click or Shift+F10 for more`. On the run page, Shift+F10 or the Menu key opens the menu of the keyboard’s
row (the selected row, or the row Ctrl+Up and Ctrl+Down moved to). A row the keyboard moved to without selecting
it shows the focus ring inside its edge, with no fill and no bar, apart from the turn (fill, bar and border) and the
targets (fill). A long list of inspiration dice scrolls to the last choice.

Numbers in tables that roll (attribute Mod and Save cells, skills, a sheet's abilities, saves and skills, a death
save's `Roll`) are accent text with a quiet underline, at least 24 px each way. Attribute rows are 24 px for this.

### Arrivals

Before a group, creature or late party member joins, save any pending steps, then write the
addition to the run file. Use this order from every page. A refused write keeps the roster,
the typed values and the next roll. A written file with a folder warning commits the addition
once. Mark present and moving a tied arrival keep the usual save on poll.

Search the creature name index for this campaign. Keep different sources of the same name in separate
rows. Select a sole exact match for hints, validation and Add. When two or more match exactly,
require a choice even if the DM types HP. Keep the chosen source visible. A prefix alone leaves the DM free to make up a creature. A new catalogue refreshes the matches
for the same words. Show all, scrolling and edits to HP reuse the matches.

The creature form starts with Search alone. Reserve room inside Search for Clear. Change reopens Search. Keep Count, Side, HP, AC and
Initiative visible with their exact values, even an unfinished number. Enter and Add use the
same checks. An invalid total keeps the form open with the reason and adds no creature.
The made-up creature form has two rows with `S` between fields. The search field
is as wide as the group block below it, so the panel has one right edge. In the form, `Count` and `Initiative` take
one word column, so their fields start at one x, and `Side` starts where `HP` does. The form's reason line (`Type its
HP. A creature made up here has no stat block.`) keeps its height when the reason goes, so Add and the groups below
stay still. Search
shows five matches; six show as six rows, since a `Show all` line would cost a click for one row of about its height.
When more match, a quiet `Show all 7` (the number of matches) lists every match in place, in a scroll list at most
eight rows tall, so the words, the chosen match and the roster stay in view. New words return to five. Its side
picker says Side and uses roster words. Under `Encounter groups` (with the count of every group offered),
`Find a group` (`kit::Picker`) searches every offered group by its name index (`ArrivalOffer::choices`), and two
groups of one name show their shortest distinguishing folders. Keep those folders in their
headings, tips and control names. Put the drag instructions with the groups. A group chosen from
the Session plan takes the same route as Find a group. Reveal its row and focus its total.
Wait for the DM to add it. If the group belongs to a different encounter, say so in the plan.
The rows are this encounter's groups, tonight's plan groups, then the
groups chosen there (`From group search`, newest first), each once under its group heading; every other group is found, not
listed. The panel is one list that draws only the rows in view (`measured_column`). Find a group finds every offered
group: one with no row gets a row under `From group search`. Either way its row comes into view with the keyboard in its total.
For a missing value name the creature once, as in `Fight after: no XP for Ghost of the Mill`.
A chosen group that comes into the plan moves under `In tonight’s plan`. The rows and the list are
made once for each read of the groups or change of the plan (`Run::keep_arrival_offer`). With no group at all, one
muted line and New group, which opens Encounters. With existing groups, offer New group in the search
and use the search words as the new group's name. Keep that search until the DM picks a group. Keep the unfinished creature on return. Each group's first
line has its draggable name, side, count and XP. Members, Initiative and Add follow. For creatures
and groups, an empty Initiative field shows what happens on Add. `Side` uses the side's initiative,
`Roll` rolls initiative and `Total` requires a number. Explain the choice on hover.
Then `Fight after: XP 450 · Low` (the word in `text`) says what the fight becomes when the group joins: the characters
who are present against the present foes and the foes in the group. R1: it never gives way; the member count, then the side,
then its XP number do (`difficulty::Line::fight_after`), and it never widens the group block or adds a line. The drag
handle's accessible description says the group's totals, `Adds 400 XP. Fight after: Moderate.`, and its hover adds the
budget line.
Dragging outlines the roster in accent. A group whose Add waits (`add_waits`) does not drag and shows no grab
cursor; its drag handle is muted, and its hover and accessible name (`aria_label`) say why (`Lost Patrol cannot
join now …`).
Add, a drop and Enter in the total go through one step (`add_group_from_panel`), which refuses a waiting group with
the same reason at that group. Above the groups, `Party not in the fight` lists each party member
(`members::source`) who is not present: one not in the run has Initiative and Add (blank rolls that player's own
initiative, never a side's total), and joins on the party side with the HP the session carries
(`Participant::carry_over`), by one step (`Run::member_joins`); one in the run as absent has `Mark present`.
Keep any existing total. Otherwise accept a total or leave it blank to go last. A single Undo restores absence and the old total.
For a creature, show retained field edits and offer Reset to defaults without changing the source.
Keep a made-up name over 120 characters in the field and block Add with the limit. The
fight's one rule (`unfit_for_combat`) refuses an arrival with no valid HP. Each arrival step (a group, a creature
added by hand, a late member, a tie's move) records what it was (`Run::arrival_steps`), and the footer's result
and its Move read that, never the log's words. A late member's sheet reaches only the Undo steps that hold them.
Added groups retain Add and name their joining round. Setup additions
say Added in setup. A status that cannot fit the member slot whole takes a full-width line above the members
and controls, and wraps there at its spaces, never inside a word. Every row keeps the shape of the widest join status
it can show (`Added in round NN`, or its own longer status), so a join puts `Added in round N` on the members' line and
moves no row. When `Will add:` and its first member do not fit beside Initiative and Add, the summary takes a
full-width line above them, so `Will add:` never ends a line. The list keeps the scroll bar's lane whether or not the
bar shows. Names include count when adding more than one creature. No confirmation is needed;
Undo names the addition with the same count, `Undo: add 2 × Wolf`. The result names who joined, in one form for a
group and a creature added by hand: `Lost Patrol joined at 9.`, `Ghost of the Mill joined at 9. Tied with Ember
Cultist at 9, placed after.`, `Wolf 1 and Wolf 2 joined at 14.` Every result is a success message, tied or not; the
`Move … before …` button below a tied one shows that a choice is open. Place the result and its Move
button under the creature form for a creature added there. For a group use the footer below the
scrolling list. Show each group’s warning beside its total only while that row is in view.
Keep the list’s own scroll above the footer. The Move button, the moved result and its Undo
name the arrival as its message does (`Move Lost Patrol before Ember Cultist`). When the roster has two groups of
one name, the arrival adds its first member: `Rival Team (Rival Captain 2) moved before Rival Captain at 14.`; the row it passed is named by its own name. When the Move
button cannot show those words whole, it gives up the whole parenthesis, never only the member's name
(`Move Shrine Reserve before Brannoch Vale`): it sits under the message that names the arrival whole and moves only
that arrival. Undo is not beside that message, so a shortened move Undo keeps the copy number and gives up the
member's name (`Undo: move Rival… (… 2) before Rival…`); narrower, the place goes (`Undo: move Rival Team (… 2)`),
then the target (`Undo: move`). Hover and the accessible name keep the whole words. The
result and its Move button stay while their step is the newest, also while the DM types search words; only a new
step or Undo ends them. The Log keeps `Added by hand` and `entered by the DM`.

Exclude missing, unread and invalid members. Say `1 of 3 can join`, `Will add: 1 × Goblin Warrior` and
`Add 1` using only joining members. Keep excluded members under Cannot join with reason and Edit group repair.
Block Initiative and Add when no member can join. Keep an invalid total in its field and show
one warning in its group with the correction. Use a small message with
an amber icon and bar and text-colour words. When the first member lacks an initiative bonus
and has no side initiative to join, ask for a total. The same check blocks Add, drop and Enter
and gives the reason (R35). Campaign → Packages opens repair.
An unread member row in the group editor uses the same compact error as an unread row in Setup.
Show the member's name, its base creature if different, the line number and the cause. Keep the
repair example with the cause. Put the path, Edit in Obsidian and Show file under the last
error for the same file. `No members can join.` in the Encounters
list is a warning `message`, in the same form as the member faults above it.
In the group editor, a missing member is one typed body fault (`BodyFault`): its warning, its help line under the
words (`BodyFault::help`: `Choose a replacement, check the packages it uses, or remove this member.`), then
`Campaign → Packages` as its repair, a bordered button whose frame starts at the warning text.
A fault's help lines come in the order they are given, before its repairs, file
line and choices, in the full and the compact form. A compact fault with help keeps nothing beside its words: its
file line and then its choices go on lines of their own under its help, at the words. Arrivals and the
selected group in Encounters show each member fault with a bordered repair (`Campaign → Packages` or
`Edit group`). In the detail pane, the repair follows the fault text when both fit. Otherwise it wraps below.
Arrivals places the repairs under the words at every width. When every fault of an Arrivals group points to
packages, its last fault also offers `Edit group` after `Campaign → Packages`. The selected group has its own
`Edit group` in the detail pane. A message action without
an icon is never a link.

Join status parts sit on one line with dot separators before the first member, in every group: never beside the group name, so no heading gives a fact of its `Fight after` line to a status and every heading gives way in one order. Use a separate line only when the member slot has no room. `Changed` keeps its muted pencil. Member names stay intact. A line never ends with a separator: the `·` moves to the next line with the part after it. Keep `at`
with its total in arrival messages. Live group notices name only the group and its initiative totals. Member names and roll details stay in Log. Arrival faults use the shared message form (icon and bar in the fault's tone, text-colour words) and the tone recorded for that fault. The same fault keeps its tone in the editor, the Encounters list, Arrivals and the session plan: an invalid value, such as `Maximum HP would become −28. It must be 1 or more.`, is an error, and so is a member row or a creature file that cannot be read (R41); a member that is missing (not in this campaign's packages) or that cannot join (a D&D Beyond link, no maximum HP) is a warning. Every view draws each member fault in its own tone. The group adds its own reason (`No members can join.`) as a warning message only when no member fault shows; with faults, `0 of N can join` and the faults already say it. Live initiative notices name who joins and the total. Before the current turn,
add acts next round. Tied arrivals name both participants and offer Move before with Undo, before the first
member of a shared-roll block. Keep tie details in Arrivals and Log, outside the Undo label.

### Saving and closing

Recovery copies keep the encounter name and preserve the other file. Start their second line with `Copy 2`, before round and state. Only file names keep the UTC save-time suffix.
The most recently closed fight comes first after any open fight. Show the order once in the heading
when at least two fights are closed (`Arranged::in_progress_order`). Use `most recently closed first`
or `open fight, then most recently closed`. Give the selected paused fight a primary Resume fight
in the details pane. Use the same words on its row. Changed on disk marks a preserved disk version
after the copy number when present. Keep last-change wording from the close dialog. Use relative time
today and yesterday, then a short UTC date. Keep Edit for recovery copies whose encounter exists
and reserve an empty slot otherwise.
Measure actions before assigning paused-row text width. Saved time follows turn without a full stop. State
words come from one function: Setup, Setup · Paused, Round 2, Round 2 · Paused, Ended · Round 2. An open run
with other unfinished copies names its copy beside Saved and in the back line.

A disconnected run has Open Settings on its header. A blocked Sync party gives the cause on hover.
Keep End fight… beside Pause fight, including on recovery copies. The Keys panel (F1) lists the run's keys.
Align the Undo and Redo buttons with the roster's right edge in play. Show an error when saving
stops. In results, put short conflict and pending-change counts below the header when they block
Close fight. Leave `L` between character sync blocks. Each block’s heading starts with the name
in `Heading` and the text
colour, ` · `, then the status icon and word in the status colour (`Brannoch Vale · ⚠ HP conflict`, `Kestrel Dunmoor ·
⟳ Sync pending`). Show Log by default below any sync issues. Keep an explicit close until the
DM reopens Log or Prep. Use the live roster’s labels and columns for the read-only final state.
Signed-out conflicts offer Connect D&D Beyond before Show file. Ended sign-in
uses muted recovery text; failed Connect retains error state. Sync stopped links to Party and states recovery: Connect, and sync starts again by itself. It is a warning in the rail and in Party's footer notice alike (R41).

Offer one way to resume an ended fight. While the ending is the newest Undo step, use
`Undo: end fight`. Otherwise offer the secondary `Continue fight` with the fight icon when eligible.
Keep Undo and Continue fight at the right. After undoing loot, show Redo and allow Ctrl+Shift+Z
to restore those exact rolls. Keep Close fight on the left beside the title, with the outcome
and XP below the title. When space is short, put Undo and Continue fight on the line below.
Reserve room for both before a
loot roll so the change in actions leaves the loot under the pointer. Shorten a long Undo label
by the live header’s rule and keep the full words in its hover and accessible name. A closed, ended run read in History has the same
secondary `Continue fight` on its own line under Read-only, blocked with `Pause or close the open fight first.` while another
run is open. Continue fight is offered only for the fight that was played last
([Running an encounter as DM](encounters-and-runs.md#running-an-encounter-as-dm)). For any other ended fight the
control is absent, and one muted `Small` sentence stands in its place and says
why, the result first (R23): `This fight cannot go on: a later fight or rest was played. Start another fight to play it again.` It is a sentence and not a blocked
button, because no step in this view makes the control work. In the ended header the sentence wraps to at most
`15 × L` wide, so Close fight and the title keep their places; on the two-line header it follows Undo on the second
line. In History it is the line under Read-only, `S` below it and `M` above `Final state`. Neither is modal, and Undo names the step: `Undo: continue fight`. End fight… opens a dialog with an optional Outcome. After Continue fight,
start with the previous outcome. Select existing words. Enter submits the outcome. Put Back to fight
first and the primary End fight second. Escape in the field or the dialog does what Back to fight
does. Keep the unfinished words.

The run has one message footer, pinned below the roster in the live and setup views (`design::Footer`). In the ended
view the footer's pane is a `Body::Content` pane, and its content is one task of two columns
(`PaneColumns::shared_task`): Final state, and the panel's column (the sync block and the selected Log or Prep view) beside it. The
footer follows the taller column, `S` below it, when both fit the room, and is pinned at the pane's bottom when one is
taller; each column then scrolls on its own. A message that comes below short columns moves nothing in them (layout
11c, M23: the shared columns' rule replaces the ended view's own `Fills` body, whose footer was always pinned). The
notices that come by themselves sit in it: the changed-on-disk choices, an error, and the warning that the saved Undo
steps cannot be read; in setup also the carry-over warning and the long-rest offer, whose result (`Party HP set to the
saved values.` with `Undo use saved HP`) leads the footer while its step is the newest. The roster sizes its rows from
its whole room, so the footer moves no row when it comes or goes. The visible list ends at a whole row above it: a
row the footer would cut is not drawn, and the overflow line counts it with the rows behind the footer, which scroll
into view. A stat-block error keeps its one-line band below the
roster. A run whose saved Undo steps cannot be read says so once, as a warning `message` with a Dismiss button. The
Log keeps the line.

The run remembers inspiration spent on a read-only character. Do not ask the DM to finish
sync for that spend. If the character becomes read-only after an edit, still warn about
values the run cannot keep, such as spell slots.
When the system writes a fight but cannot confirm its folder, keep the fight on that file, including
a new fight or a recovery copy. Show the warning alongside any later refusal until the DM dismisses it
or a write succeeds. Name the fight before the file and offer Retry save. Show it before closing the fight or Splat. Let the DM close after reading it
without making another copy.

Pause fight and Close fight return to the page that opened the fight. The strip, the open row
and a restart keep that destination even after a visit to a different page.
Pause fight and Close fight act at once only when saved with nothing unsent. Otherwise ask for a
choice. Keep Pause in the title and actions for a running fight. Back to fight returns to the first
unfinished field when saving the draft failed. Name the fields and their participants. If a
recovery copy fails, show the cause, folder and retry advice in the dialog and the file warning. List
lost changes on separate lines, up to three, then the remaining count. Deleted runs with unsent changes use
warning. App close says Keep running, Keep recording or Keep processing for each task; recording and job
titles name the unfinished session.

When closing the run or Splat would lose sheet edits, name each character and the affected values.
Include edits awaiting a first read or write, even if sync has stopped or a conflict is open.
Use the same rule on Party. On reconnect, keep a changed resource that has disappeared from
the sheet as a conflict. Do not send an update to a missing resource. A sheet with a pending
edit waits for review before a rest changes its values.
Offer `Open Settings` or `Review conflict` where applicable. Only saved values can wait for the next sync. If a
copy cannot keep the edits or an unfinished draft, `Save as a new file` leaves the run open.

Name each unconfirmed Party sheet and show its pending values and next step. When only those changes
remain and the local copy is safe, offer `Review sheet changes` and `Close now`. Explain that closing
keeps the local copy and that a different value needs a decision on return.

A live row's conflict link opens that character's card. Review from the header, strip or either
close dialog opens the first conflict. In each case, stop targeting, clear Amount and show the
choices at the top of the card. Offer to close and choose next time only when Close now works
and the run keeps the values. While a sync change is not
confirmed, the close waits: the title names the conflict, and the cause shows once, in muted `Small` text `S` left
of the blocked close on the action line (after the red close when that is the only close), in the ended view's
exact form: `Settle 1 conflict first.` No body line repeats it. A close keeps the
run's Undo steps, so no close words say that Undo ends.
The app-close and run-close dialogs draw their recovery actions through one shared function: bordered secondary
buttons on one line, Open Settings before Review conflict, and the first one's border starts at the dialog text. Stop and
close is secondary when saved work remains. While the run-close dialog is open, the run's footer line stays behind it
as it was; the dialog takes the input.

Incoming sheet changes remove only that character's Undo steps. Remaining snapshots keep current sheet values.
Atomic steps involving others end older affected steps when needed to avoid stale values; Log names each
removed step. DM conflict choices are named Undo steps. Sync-choice Undo names the character or count of
characters.

## Sessions and the timeline

### Preparing a session

The session picker is the page title. Show the number and title once (`Session 18: The drowned bell`,
or just `Session 18` for an untitled note). Use that same name in search
results, Notes panel, warnings and confirmations. Keep the pencil and the quiet **New…** action beside the title.
Put **Templates**, **Show party** when needed, **Play session**, **Record** and **More actions for this session**
after the title controls. Keep the picker and actions above the panes so switching views leaves
them in place. On a narrow page, reserve a second line for the recording controls and
**More actions for this session**. A save failure or file conflict leaves
the title, notebook panel and open plan in place. Explain why changing sessions must wait.
Use **New session** as the heading when creating a note. Keep the session list beside the form
when it fits. Without the list, label the previous title and date **Previously selected**.
The draft menu and the close prompt open the chosen form. Keep other unfinished forms with their sessions.

The session number, title and date form one edit. Ctrl+S in any of those fields does the same
as **Save session**. The note body still saves on its own. While the details form is open,
show **Note saved** for the saved body. Ctrl+S in the note leaves the details pending.
Choose **Create session** or press Enter in the new session form to create a session.

The left panel, the editable draft and Lookup share the window. The panel has one control
with two buttons (`selector::render`). The icon hides or shows the chosen view
(`Ctrl+Shift+\`). The menu names the view, marks the current choice and opens the chosen view
even when the panel is closed. Keep both buttons visible when the panel closes.

- **Compare** shows a read-only note. With room and another note available, open it by
  default. Without room, start with the panel closed. With only one note, offer **Outline**
  as the first view and explain why Compare needs another note.
- **Editor** shows a second editable view of the full draft. Keep its caret,
  selection, scroll position, source mode and search separate from the main
  editor. Both views share one draft, save state and typing history. Keep the
  left editor’s place when switching views or folding the panel. Align both
  panes at the top and bottom. If two columns cannot each fit `PANEL_MIN_WIDTH`,
  stack the editors at full width. Open **Plan** above both. Keep its menus clear
  of the editor scroll bars. Open Find and Replace at the foot of the editor
  that has the keyboard. Keep the other editor’s full height.
- **Outline** shows the headings and links in the draft.
- **Canvas** places World notes beside the draft. Give the canvas its own
  splitter width, initially two thirds of the page when the draft has room.
  Keep Plan above the draft. Keep the canvas names and actions above the
  scrolling area. When the names do not fit, offer a searchable picker.
  Each canvas keeps its own scroll position and selection during a visit.
  Select a card to bring it forward. Drag its title or use the arrow keys on
  the title to move it. Hold Shift for five steps at once. **Cards** finds
  a card by name, type or file, even behind another. Use the same [canvas controls](#canvases) as World.
  Show **Place**, **Home base** and **Part of** separately. Use the same
  Place edit and Undo as World. An arrow records an idea on this canvas.
  Open the target picker directly for a keyboard user. Give each outgoing
  arrow a named remove button on its source. Return focus to the source
  after adding or removing an arrow. **Resume arrow** offers unfinished
  labels with the names of their canvases.
  Use the shared World draft for inline editing and keep **Insert link**
  on each resolved card. The action returns keyboard focus to the visible
  session draft. Keep a selection intact if it cannot be used as link text.
- **Recordings** holds audio, transcripts and processing actions. The count beside the date and
  **All recordings** return to the list. Use left and right arrows to step between transcript parts.
  Mark the live file with an icon. Keep the microphone and clock in the header. Show progress
  and **Cancel** on the file being processed. While cancellation waits for the current step,
  explain the wait. Show the outcome on the finished file.
  Under each available **Process** button, say what will be sent and where, even when
  several files use the same service. Use the same words on hover. When the button gets
  keyboard focus, bring the button and its notice into view together.
- **All sessions** opens the searchable list. `Ctrl+\` opens this view from any other
  view and closes it when it is open. Keep the list open when the DM chooses a note.
  Show the list when no session is selected. Keep Clear inside the search field.
  For a body match, show the matching line and jump there on open. Keep the query.

Keep the chosen panel and whether it is open for each campaign, through Create and restart.
An automatic layout stays automatic until the DM chooses a view or toggles the panel.

Keep the left panel, draft and Lookup side by side except for stacked editors.
On a wide screen, keep Lookup beside the notebook. Allow the full drag range of both
panels and two reading measures plus gutters for the draft and its comparison.
Canvas and the notebook without Lookup can use the full window.
The five views other than Canvas share one saved width. The editor keeps its minimum width even
if a narrower list width is saved. In a narrow window, let the columns shrink
and their controls wrap. Reserve space for Lookup when it fits at its saved
width. Keep a draft the DM resized in place when Lookup opens if it still fits.
Keep the outline actions just below the headings when there are only a few.
Wrap the two move arrows together. Put a refusal in the panel footer.
Resolve a link to a section in this note from the draft's own path. A Ctrl+J
jump within the session page keeps Lookup open.

The shared column grows to 640 px by default. Comparison text wraps to its
width. Use Left or Right on the splitter to resize it. Home or a double-click
restores automatic sizing.

Each heading comes from the draft's Markdown parse. Its linked notes sit
under it. Ignore links in comments and code examples in the outline and live reminders.
Start a new session note in the empty **Plan for tonight** section. If that section is
missing or already filled, use the first empty section after the title, then the first
line of prose, then the end of the note.

The outline and **Sections** menu use the same jump. For an empty section, show its
heading and put the caret below it. As in a new note and with Ctrl+J, reuse blank lines.
Add any missing gap above the new text and before the next heading with the first words,
in the same Undo step. For a section with content, put
the cursor at the start of the heading text. **New section** inserts a sibling
after the selected heading and its children. Without a selection it adds a heading at the end.
The up and down buttons exchange whole sibling sections. After an insert or move, the editor
selects the heading. Tab back to the outline and the keyboard follows that same heading, even
when two headings share a name. Each change is one text step in the
draft, with the same autosave and Undo as typing. **Scene** adds a task to the plan. Only Markdown
headings supply the live section menu.

**Link** opens the note editor’s picker at the caret or over the selected words.
Escape leaves the draft unchanged. A link opens Lookup beside the draft. **Keep Lookup open**
keeps the panel in place when the DM changes sections. Closing the panel releases the lock.
**Pin** saves a reference on the DM screen. The heading must be unique in its note so the
reference can find it again.

Both titles are searchable by session number, date, title and note text.
Show a matching line below the title for a body match. Open the draft at that
passage or show its first matching word in the reference’s Find bar.
**Ctrl+Shift+O** chooses the session to edit. **Ctrl+Shift+P** chooses a read-only reference.
Start with the preceding session, or its nearest neighbour for the oldest note.
**Alt+Page Up** and **Alt+Page Down** move to an older or newer reference and skip
the draft. Keep the comparison choice for each draft and the scroll position
for each reference. Switching references leaves the draft, event destination
and session in play alone. Use the same session name as the title picker. Keep it on one
line with an ellipsis when needed. Reserve room for both arrows beside it. On the next
line, **Open** beside **Read only** opens that session for editing at the selected Find match
while the text still matches. Keep Last time and Carry over
with the draft as the reference changes.

Use quiet header actions for **Play session** and **Return to play**. Keep the accent fill
for the main fight or recording action.
**Play session** makes the open session current and opens the DM screen on the chosen heading.
It leaves the date alone. **Prep** returns to drafting. Opening or creating a different draft
during play leaves quick notes, runs and events with the session in play. **Return to play**
keeps the live section, grid, tabs and reading positions. If a repeated heading disappears
and its passage cannot be identified, ask the DM to choose the section again.

Play, Start round 1, resuming a live fight and starting a recording share one session.
Keep quick notes, automatic World Log entries, party rests, recording and combat together.
Opening Setup, reading History and preparing a future session leave play alone. Keep the
same session between fights and after Stop recording. Offer **Switch play to this session**
under **More actions for this session** in the other draft. After switching, **Prep** returns to that draft.
Put **End play** last in the bar. It clears the play choice. Keep the last section in this window
for the next **Play session** on the same note.

Remember the session and live heading per campaign in this window. After restart, the DM screen
uses the play bar to name both. **Resume session** starts play. **Dismiss** forgets
the offer. Keep the bar at its usual height. Use **Resume fight** for a paused fight.
If the selected heading already names the session, show it once in the section
menu button. Its hint names the session and the choice.
Until the DM accepts it, leave new work unassigned when the suggested session is the
interrupted one, even today. A reopened fight retains its own history. Follow a
moved note by its session ID. If a note is missing, unreadable or has two copies, name the session and
explain why **Resume session** must wait. If the heading is missing or its name was repeated at either visit,
show **Choose section** when headings are available. Offer the numbered menu.

Offer **Show in play** when the DM selects a different heading in the live session’s outline.
Number repeated headings (`Tower · 2 of 3`) in the outline, the `Sections` menu and
the live section menu. Check the current section in the live menu.

Show the live section menu after **Play session** when the note can open without a conflict
and has headings. Without a last section, start on the selected heading or the first heading.
Keep the menu in the play bar on every grid, even when the grid has no reader. The
section's words and reminders appear only in a [Current section tile](#current-section-tile).

**End play** returns to prep. While combat is running or a recording is live, block End play
and a switch to another session. Keep the current
session available. Tell the DM to pause or close the fight, stop recording, or do both.

Show `Source` below the draft, even for an empty note or during a conflict.
The button does the same as Ctrl+E. Source shows Markdown throughout the editor,
including the plan, comments and embed references. Keep the DM's heading
folds. In source the button says `Formatted`. Reserve room for the longer label in both views.
Keep the visible caret in place from the first frame, as far as the new scroll range allows.
Mark focus and file drops with the note editor’s ring. Give the left editor its own
**Source** button. Name its position, **Left** or **Top**. Each button changes only its editor.

The Notes panel has its own title line with the note’s title, date and close icon.
Keep Close clear on the right. Put the save state, **Sections** and **Source** at the
foot of the editor, as on Session.
The rail and the bottom banner also report another session’s recording, processing and failures.

Edit the number and title in place of the title picker. Edit the date in its own
place above the draft. The pencil (**Rename session**) and F2 on a session row focus the title.
Pressing **Edit date** selects the date. For a date edit alone, leave the title in place and put
**Cancel** and **Save session** beside the date. Show the full form if the title or number has pending edits.
Accept calendar dates in YYYY-MM-DD form. Up advances one day. Down goes back one day. **Save session** or Enter
saves all three fields together. A date change updates only a template date line
under the session heading. Its entire text is the date or the date followed by
a comma, a space and the campaign name. Keep dated prose visible and unchanged.
Escape leaves the form and keeps its unfinished fields with the session. Mark a changed date **Unsaved date**.
**Cancel** discards the edits. Offer **Undo** for the discarded fields until
the same form opens again or the file changes.

In **More actions for this session**, put **Edit date…** above the rule for **Delete session**.
Use the same command on the list row. Both menus say **Delete session…** when several
files share the session ID. Check the session and the revision shown when the menu opened.
Report a refusal in the page footer. Check for a running fight, recording or processing
before asking and again before deleting. Events, runs and recordings keep the session’s ID.
When the disk has a Trash and the session has one file, move it there and say what stays.
For multiple files or a disk without a Trash, ask before deleting. Use the full session name
in the question, for example **Delete “Session 18”?** List all files.
Offer **Separate copy** beside each additional file. Start on **Keep the session**.
Use **Delete all files** for multiple files going to the Trash. Use **Delete for good**
when the disk has no Trash. At confirmation, recheck the question, files and contents.
Show `Deleted “<session>”.` with **Undo delete** in the next visible session’s footer.
At the end of the list, select the preceding result. With no matches, keep the search and Undo
visible. Keep one result per deleted session. Undo restores an unfinished scene as a draft.
A permanent deletion has no Undo.

The list starts with a search (`Find a session…`, with `Clear` inside it while it holds words). It shows the
sessions whose label, date or note words hold every word typed, each as part of one word; a search with no
match says `No sessions match. Try fewer words.` It reads the folder's word index, which follows each read of a
note, never the notes. The list is a key list (Lists and rows): Down, Up, Page Down and Page Up in the search
move the active row (from the open session's row when it is shown) while the search keeps the keyboard,
Enter opens the active row's session (and Space too in the list), and Escape in the search clears its
words. Only the rows in view are drawn.

### Notes and templates

In formatted notes and their previews, type and spacing identify headings. Leave out the
decorative rule under a heading, including while typing. Keep the DM’s own thematic breaks
and blank lines. Source can underline a section heading to identify its markup.

Notes are Markdown in the campaign folder. Store exactly what was typed so Obsidian reads the same text.

The note editor and the Reader mark a possible spelling error with a wavy line in the error colour.
Omit spelling marks in Lookup’s read-only session text. Keep them in the session editor.
In the editor, right-click the word or put the caret in it and press Shift+F10. Choose a
suggestion to replace that occurrence. Ctrl+Z undoes the correction. In a table, the same
menu also has the cell actions. Separate the spelling suggestions, **Add to campaign words**
and the table actions with rules. **Add to campaign words** accepts the word across the campaign.
Every editing menu includes **Cut**, **Copy**, **Paste**, **Paste as plain text** and **Select all**.
Cut and Copy need a selection. Paste at the right-click position when there is no selection.
The menu can extend beyond the editor. Leave room for a scroll bar when the list is long.
The last addition has its own Undo until the list changes or the campaign closes.

Use the computer’s language preferences when Splat starts. For each language, try the installed
regional dictionary, the matching built-in dictionary, then an installed language-wide dictionary.
Splat includes Australian, British, Canadian, South African and US English. If nothing matches,
use US English. Restart Splat after changing the computer’s language or installing a dictionary.

Accept the active campaign name, World, creature and character names and aliases, party names and the
words in registered reference packages, including the built-in rules. Follow changes to those
sources without copying their words into the [campaign word list](obsidian-file-layouts.md#campaign-words).
Check only visible prose. Skip code, link destinations, addresses, dice and identifiers.

Use one `NoteEditor` for each view of a draft. Put the caret in the formatted text and edit it
there. The Reader draws the document. A text input fits over the active block or blocks, from
one end of the selection to the other. Keep the same text edge, width and type, without a second
frame, fill or border. Headings, emphasis, inline code and link labels keep their styling as the
DM types. Bold and italic together use the semibold italic face in either order.
Editing a label keeps its destination. For example, changing the label of `[[Gate]]`
to “Door” gives `[[Gate|Door]]`.

The Markdown is the document. Keep selections, link targets, spelling edits and Undo in its byte
positions. Only the active input needs positions in the displayed words. `NoteModel::display`
maps the source and selection to the input. `take_display` maps each replacement back to a
Markdown edit. Preserve the marks outside the edit and keep paired marks together. Ctrl+C
copies the selected text as shown in the input. Include the Markdown for complete spans in
clipboard metadata for use in Splat. Ctrl+X puts the Markdown on the clipboard as text,
so moving a sentence keeps its formatting and link destinations. Leave hidden comments
behind. If a selection contains a hidden comment, refuse an image or a link insertion
before creating a file. An ordinary text edit keeps the comment.

Start a new typing step after a pause of at least 1.5 seconds. During continuous typing,
start a new step at the next space after 80 bytes of Markdown, or before joining edits
would take the step past 128 bytes. Never split a single paste or input method commit.

Ctrl+E switches every block in the focused editor between formatted text and Markdown.
Keep the caret, both ends of the selection, its direction, the scroll position and the draft's
typing history. Other views of the draft keep their own presentation. Respect the editor's
window in the Notes panel and in section tiles, including for Find and Replace.
Turn off previews and show callout markers. Use the
Reader's type with faint markup. Code blocks, managed data, HTML and rules open as source
even in a formatted note. Keep syntax visible when there is no reliable map to the words.

Use written spacing. Each source line keeps its line and each blank line takes a line of space.
Outside paragraphs, headings, tables, code and HTML, a line of spaces and tabs is blank.
Inside a quote, the same line with a quote marker counts as a blank run inside the border.
A `>` outside a quote stays part of the text. Keep a list item's bullet, number or task box
in the mark's column and start the input at the words.
An open block of italic words, such as an item in a quote, wraps in the italic face. A code block
opens in `Mono` and keeps the prose line height, including the lines with its fences.
Inline code uses Hack at the surrounding size, including while the DM edits it.
In Formatted, the mark shows as source only while the selection reaches into it.
In Source, keep the Markdown marker visible in its column. Left from the words' start, Home,
Shift+Home, Backspace and a delete to the line's start there act on the mark's bytes as in a plain text
area, and the mark is drawn again when the caret goes back to the words. Up, Down and a click on an
empty item put the caret after its mark and any spaces. If a click or plain Up or Down places the caret
after a bare mark, the first text typed there adds a space if needed. A block such as `- # heading`
opens with its mark as source. A cell has its own focus ring. Elsewhere the frame's focus colour
is the only sign of the keyboard. A new note is fully drawn at rest.
An empty note says `Nothing written yet. Type [[ to link a note, or / for commands.` in
Small muted words: the one quiet line that names the marks that link.

In an ordinary Markdown table, click a cell to edit its source in place. Keep the heading
and body type, row rules and the other cells. Give links in both editable and read-only cells the
same underline and accent colour as prose links. In a reader or preview, click or Tab and Enter
to follow one. Drag to select across the pinned column and other cells. In an editor, click to edit. Tab and Shift+Tab follow reading order.
Up, Down and Enter move by row in the same column. Enter stays in the last row and points to Ctrl+Alt+Down to add a row. Escape
then Tab leaves the note. Keep the source spacing and escape a literal bar as `\|`.
Allow Bold and Italic on selected words within one open cell. Keep the column separators,
link destinations and other cells intact. Draw the styles when the cell closes.
Selections across cells, transformed tables and **Edit table as source** open the whole table.
Ctrl+Home and Ctrl+End enter the first and last cell when the note starts or ends with a table.
After Replace, Undo or Redo, return to the cell at the new caret position. Keep a whole table
open when the DM chose to edit its source.

Hover over the table for one strip on the right to add a column and one below to add a row.
Keep them visible while editing a cell. Hover over a heading for a button inside it to insert
a column to its right. The first column has a button to insert a row below. The first heading has
both. Each target takes at least `MIN_TARGET`. Right-click or Shift+F10 opens the cell menu.
Show the first spelling suggestion when available. Always put clipboard actions before table actions.
Ctrl+Alt and an arrow insert in that direction. Explain blocked shortcuts with the menu’s reason. Keep the header first. Put the caret in the new
heading or the first cell of the new row. The menu also offers **Delete row** and **Delete column**.
Keep the header and at least one column. Undo takes back each change in one step.
For a paste with line breaks, say `A cell holds one line.` and offer **Paste as one line**
and **Edit table as source**. Wait for the choice.

Once open, a block stays open while the keyboard is
elsewhere. Line endings are not words: the note reads a file's `\r\n` as `\n`, and so does text from outside
where it enters (a paste, clipboard words typed beside the Notes panel,
generated words), before any place is taken from it; a save writes `\n`. The Undo of a saved act runs only
while every write of the file since that act was another recorded act of the same note (so the Undo of
one fight's rewards keeps another fight's): any other write (the DM's typing saved, a reload of words
from outside, Overwrite) ends the Undo of every act before it, and it refuses with its reason and changes
no byte. A read never counts as unchanged: the file must hold what Splat wrote. The Undo then puts back
the file's exact bytes from before the act (its line endings too) while no act came after it; after
another act it takes out exactly the bytes its own write added, as its record says (a lead it left
before a following block becomes that block's act's), and nothing the DM typed.
Every write of the note's file goes through the one guarded writer, and the Undo of a saved act is made from
what that writer did (`note_draft::WriteUndo`). A block the caller manages (`Markdown::managed`: a world
entry's Splat data call-out or a `<!-- splat: -->` comment) is one muted `Small` line, `⋯` and its name
(`⋯ Splat data`), whatever its length. The caret opens it whole as source and moves the blocks below it.

- The keys move through the note as through one text: Left, Right, Up, Down, the word keys, Backspace and
  Delete cross from one block into the next, and their Shift forms extend the selection across blocks. Home
  and End act on the line, Ctrl+Home and Ctrl+End on the whole note, and Ctrl+A selects the whole note.
  PageUp and PageDown scroll the note by its height less one line; the caret stays. Ctrl+Z and Ctrl+Y step
  through the whole note's edits, across blocks. Up and Down are Splat's own, inside a block and across,
  by rule V: what the DM sees is where the move starts and ends. V1: a move starts from the caret (or the
  head) where it is drawn. V2: it ends on the row directly above or below that one in the drawn document;
  on the note's first or last row the caret stays (a selection becomes a caret at its head) and the run
  keeps its x, and with Shift the selection reaches the note's start or end. The drawn document is one sequence of rows: the open block's
  rows and every drawn block's rows. Every drawn block gives at least one row (`block_rows`, with no
  wildcard arm): words and a table give their own rows, a blank run, a hidden block and a rule give one
  row per source line, and a figure gives one row. V3: on that row the caret takes the stop nearest the
  run's x (a row shorter than it takes its end), but where V6 brings it back. A row's stops are the bytes the caret is drawn at on
  it, and the row's end is one of them. On a drawn row they are the bytes
  the Reader draws a caret at (`DrawnRow`): a byte on a soft wrap is a stop of both rows, a byte the
  Reader does not draw (a line's hidden blanks, a list item's mark) is none. An empty list item has
  one stop at its typing position to the right of its mark. A blank line has one stop at its source
  start. The mark of an item that opens whole as source gives a stop at its line's start.
  V4: the caret is then drawn on that row. A row is named by its block's source start and
  its line in the block, not by its y, since opening a block can move rows. In the open block a row that
  goes on after a soft wrap ends before its last letter, since a caret at the wrap itself is drawn at the
  next row's start. V5: the next letter goes where the caret is drawn. V6: Down then Up (and Up then Down)
  with no clamp between returns to the same byte when the run started on a stop of its
  drawn row; otherwise it returns to the stop of that row nearest the run's x (a byte inside an open
  block's hidden marks, such as a list item's `- [ ] ` or a heading's `# `, is no stop once that block
  is drawn again). V6 wins over V3 when a block that opened or closed between the two keys drew that
  row anew and put another stop nearer the run's x: the caret comes back to the byte the DM left. One
  function picks the stop on every row, the open block's and a drawn one (`moves::pick`); the run
  keeps the byte its last step started from until the run ends. A plain Up or Down with a selection
  starts from its head too, and leaves a caret. A run keeps the x of its first key
  until another input, an edit or a press; a scroll (the wheel, the scroll bar) is no input of the
  note, so the run goes on across it. No move waits for a paint: when the frame on screen is not of
  the current words, seat, selection and window (another key or a write since the paint), the move takes
  the model's hard lines at once: the line above or below in the source, at the same column in characters,
  clipped to that line's end. A plain move also stops at or after a list item's mark. On the first or
  last line the caret stays (Shift: the start or end). That fallback keeps no x: the next key starts
  a run.
- Click a link in a drawn block to follow it. Inside the active input a click places the caret.
  Ctrl+click or Ctrl+Enter follows the link there, in formatted text and in source. On hover,
  explain how to edit or follow an active link. Keep the hint clear of the line under the pointer
  and small enough to fit in the blank line between paragraphs.
  For a drawn link with an editable label,
  show `Right-click for Edit label` on its preview. Resolve references against the whole note.
  Ctrl+Enter elsewhere does nothing and adds no line.
  The note's editing keys act while its input has the keyboard. Shift+F10 also acts on a
  focused link. Controls such as a typed roll keep their own keys.
- At an empty caret, show the pending style beside the caret until typing or a move.
  If a selection cannot take a style, explain the boundary it crosses.
- Right-click and Shift+F10 open the same menu on selected words or a link. Put the menu
  below the line or above it near the bottom edge. Keep the line clear. Show **Edit label**
  for an editable link and **Follow link** for a destination the editor can open. **Edit label**
  selects the label in formatted text so typing preserves the destination.
  **Change link** opens the picker with the existing target and keeps the label.
  **Remove link** keeps the words. **Open beside** opens a single resolved note in Lookup.
  For selected text,
  show **Bold**, **Italic** and **Link** with their keys and check marks before the clipboard
  commands. Use the shortcut's rules to decide if a command is available. Keep any spelling
  and cell actions in that menu. Show the shortcuts under **In a note** in F1.
- Give each key one row in the note's key table. Finish any input method composition first,
  keeping its letters where the DM typed them. Take the replacement range and the new text
  from the input. Pasting identical text still counts as an edit. Map the range back to the
  Markdown before sending the edit to the draft. Use the text that came with each report.
  Another key can change the input before the report arrives. Wait for any composition to end
  before following an outside change. Clearing the marked text cancels the
  replacement and keeps the selected words. A commit replaces the bytes it began over. The draft carries
  the edit into the newer words by matching lines and then words within changed lines. Each comparison
  has a step limit. Past it, the remaining run counts as one change. Whether a composition is open is the
  text area's marked text (`NoteHandle::composing`, which the DM screen's tiles and Sessions read). Every
  move of the DM's takes one order (`NoteState::dm`): a composition ends where it is, those letters go to
  the draft and the editor takes the draft's answer, and only then the move acts, on those words. A write
  of the app's into the editor (a placed caret, a reset) ends a composition first too: its letters are
  kept. Where its place is not certain the synced words stay, and the composed letters land at the nearest
  certain place, with the caret after them.
  A press on a task box gives the keyboard back to the note, so Ctrl+Z after it takes the tick back.
- All note editors use the same Markdown keys. Each rule takes the words and selection
  (`markdown_keys`). The rule proposes its edit and
  declares what it changes; the editor's guard (`kit::markdown::keys`) prepares the Reader's own
  blocks before and after the edit, with the campaign's index and art, and the key acts only where
  **what the Reader draws changes by what the rule declares, the declared change happens, and
  nothing else changes**: every link and image keeps its destination as written; every block that
  does not hold the edit is drawn the same (the next items of the list may count one more or one
  less); the links of the blocks that hold it go to the same targets, and their figures, captions,
  tables, headings and rules are the same; their words, with their looks, are the same but for the
  declared change. A figure written in the words (`[image](url)`) is a figure to the guard while its
  art loads. The guard runs on a key press, never on a frame: the one parse of the words before and
  after says that the top-level blocks outside the edit are the same, and the Reader prepares only
  the blocks that hold the edit and one on each side (the whole note where the note has reference
  definitions or a block outside changed), so a press stays within a frame on a note of 100 KB. The
  parse decides what a line's marks are, never a text pattern. Enter with the
  caret after the marks of a list item or quote, on a line with words, splits the line at the caret
  (a selection on the line goes first), and the new line starts with the same blanks and marks: the
  same bullet, the next number, an empty task box; it declares one new item in the same list at the
  same level, with the words after the caret. After words in a later paragraph
  of the item, Enter takes the marks from that item's first line. When the list starts directly
  below a paragraph and the split leaves its first marker empty, Enter puts a blank line before
  the list so the paragraph stays a paragraph. Enter in a quote continues the quote. A new blank
  quoted line may split the paragraph at the caret into two paragraphs in the same quote.
  On a line with marks and no words, Enter takes the marks away or moves a nested item out one
  level to its parent item's marker. When an empty quote starts on an item's marker line, Enter
  removes the quote and keeps the item.
  Everywhere else Enter is a plain line break, as Shift+Enter always is: in code (a fence not closed
  yet runs to the end of the note), a table, HTML or a comment, and wherever the Reader would show
  more than the declared change (a paragraph below that would become code, a list that would start
  at another number, a link split over two lines). Ctrl+B puts `**` around the selection and Ctrl+I
  puts `*`; when those marks are already there, the key takes them away. It declares the selected
  words with the one style on or off, and a bold name the campaign knows may become or stop being a
  link to Lookup; marks that would change a link's target, a figure's caption, a heading, or words
  the Reader shows another way (`&amp;`) do nothing. `*` and `**` are not confused: Ctrl+I on
  `**word**` gives `***word***`. The style must happen on words the Reader shows: every selected word has
  the mark after the key (or loses it, but where a mark of its own holds it), so marks in a link's
  destination or title do nothing. Blanks at the selection's ends and a line's marks stay outside the
  marks, and the selection stays on its words. With no selection in formatted text, keep
  the chosen style in this editor only. Ctrl+B and Ctrl+I can combine. Wait for the first
  words to add the marks in the same Undo step. Moving the caret, leaving the field,
  Escape, Undo or switching to Source cancels an unused style. In Source and plain Markdown
  fields, put the caret between the new marks immediately. The same key inside an empty pair
  removes it. Tab or Ctrl+]
  in a list item nests the items the selection is on under the item above them, with everything in
  them: the first one's marker lines up with the items already nested there, or goes one level
  deeper: blanks to the words of the item above, or a tab where a line of the items is indented with
  one or the list nests its items with tabs (a list that nests none follows the note's nested
  items) and a tab reaches those words. Shift+Tab or Ctrl+[ moves them
  one level out, to their parent item's indent; the items after them in their list are then
  theirs (a numbered list of them starts at 1, unless they join a list of their own marker
  that the moved item ends with). A numbered item that starts a list counts from 1, one that joins a numbered list with the same
  delimiter (going in, the last thing in the item above; going out, its parent's list) counts on,
  as the Reader counts. A number with more or fewer digits keeps the item's other lines under its
  words. A tab that still reaches those words needs no extra blank. The key declares the moved
  items one level in or out. The list's numbers
  may change with them, and nothing else may change. The edit
  holds only the bytes it changes, so a selection elsewhere in the list stays. The first item of a
  list cannot go in and a top-level item cannot go out. An item in a quote moves neither way. An
  item whose parent holds more after its list (a paragraph) does not go out. Each moved line must
  have the first item's indent. A move cannot change the indent or a number inside a code block,
  an HTML block, or inline HTML or a comment over several lines. A number before a comment can
  change when the comment stays intact. In a list item Tab and Shift+Tab are the
  list's, also where the item cannot move, and Escape, then Tab or Shift+Tab, moves the keyboard on
  (only the Tab right after the editor's own Escape); while the NPC card is open they go into it
  (`links::tab_in`); everywhere else they move the keyboard on (`markdown_keys::in_list_item`). Ctrl+] and Ctrl+[ do nothing where no item
  moves. The plain Markdown source field (`TextEditor::markdown_source`) does the same. Each key is one
  Undo step, and Undo gives back the words and the selection from before it. While the input
  method holds marked text, Enter acts as before, and Ctrl+B, Ctrl+I, Ctrl+] and Ctrl+[ do
  nothing: the composition goes on. Tab ends the composition first, then acts. Ctrl+Shift+Z is Redo in every text area, as Ctrl+Y is.
  Ctrl+V of one address the Reader follows (`https://` or `http://`, `note_editor::web_link`) over
  selected words on one line makes them a link, `[words](url)` (`markdown_keys::link_over`; a URL with a
  bracket goes in `<…>`), one Undo step, the caret after it. The Reader decides
  (`KeyReader::accepts_link`): every link keeps its destination and it draws one new link, to the URL,
  over the selected words. The URL rule applies to selected words outside code, tables, HTML and
  comments. When it does not apply, Ctrl+V on Linux in notes and Markdown source fields
  turns clipboard HTML into Markdown when the clipboard reader can get it. It keeps headings,
  lists, emphasis, web links and simple tables. A link to an address the Reader cannot follow keeps
  its label as text. The usual paste applies when HTML is absent or cannot be converted.
  Pasting a complete copied link over another complete label replaces the target too,
  even when the labels are the same. Ctrl+Shift+V pastes the text alone.
  After a step of the run, Enter in a list makes the list's next item, with no break before it.
- While the left button is held, no block opens or closes: the rows under the pointer stay where they are
  from the press to the release (the hold). The note's frame keeps its words in place when it takes the
  keyboard (a press on a note at rest gives it): its edge's extra width at focus is room it keeps without
  it (`field::steady_frame`). A press changes nothing in the note; its release, as a click,
  puts the caret at the character under the pointer and opens its block. **A gesture that starts and ends
  inside the open block gives what the text area gives for it** (a click, a double or triple press,
  Shift+press, a drag, a drag left or right of a row, a double or triple press held and dragged): the
  editor owns the gesture and follows the text area's own rules. A second press selects the word, a third its
  line: whether a press is a second or a third is the platform's click count, as for the text area (on
  Linux, within 5 px and 400 ms of the last press). In the active input use the second press's
  character. After a press on drawn text use the first press's character, even when the second
  press comes before the next frame. Apply the text area's word and line rules inside the block
  where the press began. Map positions in the input back to the note's Markdown. A double press at
  a paragraph break leaves the caret there and takes no blank line. At the end of the note it selects
  the preceding word unless the note ends in a line break. Letters, digits and `_` make a
  word, a run of blanks is one, and any other character is one alone, so a double press at a word's end
  selects the blank after it and one in `12.50` selects `12`. Drag after a double press to select
  whole words or after a triple press to select whole lines. The first word or line stays selected.
  On a row of the open block, a point past the last character's left edge is the row's end: right of a
  soft-wrapped row that is the next row's first byte. The caret stays on the row the DM clicked, even
  when a click on the other row selects the same byte. A second or third press counts only while the frame
  puts the words where the first press read them: after a scroll (also one while the button was held), a
  load, an edit, a key or the keyboard leaving the note it is a first press where the pointer is. In the
  open block a first press that moved while held (a drag of a few characters, or none) still counts as
  the first click, while that block is the one open; a drag from drawn text does not (its release opened
  the blocks it touched). Shift+press extends the selection to the
  pressed character. A press that waited for a paint (it came before the frame showed the last click)
  keeps the place of its release: a later move with the button up is a hover. A press below the last
  block puts the caret at the end. A press or a release does not
  scroll the column: the caret is where the pointer is. A control in a drawn block (a link, a task box, a
  figure, a Roll button) acts at its release, as a click: only when the release is on it, within 3 px of
  the press, in the same preparation of the words it was pressed in, and only by the left button's
  release. A load in between (even one that a sync makes, or a composition's end), a key, a move past 3 px
  (a drag), or a press that ends without its release (the window is no longer the active one, or the note
  loses the keyboard during a drag) lets go of it, and its release does nothing. A press held long is
  still a click. A task box acts at the next draw, and only while it is the same item (`Controls::control`)
  in the state it was painted in (`Controls::task`, the one rule for the Reader's boxes and the note
  editor's): it flips the box (ticked or not, one Undo step). A box whose item is gone, or whose state
  changed after its paint (a sync ticked it), does nothing; a press made on older words than the draft's is
  not carried to newer ones. The pointer is the text pointer over the words and
  the hand over links and task boxes.
- The editor owns a drag across blocks, including the active input. Start the selection at the pressed
  character. Shift keeps the selection's anchor. A second or third press keeps the first press's
  character. During the hold, the head follows the character under the pointer in any block.
  Keep the open block in place and show its part of the selection in the input. Show the rest on
  the drawn rows. In Formatted, select a table row, figure, managed block or rule as a whole.
  Outside the text, left or right of a row is its start or
  end, above the first row shown the start of what the editor shows (the Notes panel's window), below the
  last row the note's end; the drag goes on over the rest of the window. The head is read again when the
  pointer moves and after a paint that shows the column scrolled or the document moved under the pointer
  (the wheel, the drag's own scroll, a narrower column). Held above or below the column, the column scrolls
  toward the pointer in the editor's own frames, as fast as a text field's own drag; it stops at the
  column's end, when the pointer comes back, at the release, and when the editor is not drawn, the note
  loses the keyboard, or the window is no longer the active one. At the release the head is the character
  under the pointer on that frame. In Source, select exactly the Markdown between the two ends.
  In Formatted, take both marks of a pair or neither (a link, a wikilink, an image, emphasis,
  strong, strikethrough, a code span). A drag between two drawn rows takes a link whole even
  when another paragraph is open. A drag from or to the open paragraph can stop inside a link label.
  Cut only the selected words and keep the target with the rest of the label.
  Take an HTML block, a comment or a managed block whole, and a table's rows whole at the ends.
  List and heading marks are no pairs. Then, in one move, it
  is the selection and the blocks it touches open; the column scrolls only when the head's line is out of
  view. Any keystroke in the window during a press or a hold ends it the same way first, before the key
  acts (also a key bound to another action, as Ctrl+J, and also while the editor is hidden), so a key of
  the open note (Copy, a letter, Escape) acts on the whole range. So does the keyboard leaving the editor,
  from its text area or, in a note at rest, from its frame; then the keyboard stays where it went. A press, its moves and its release quicker than a frame select as a slow drag to the same
  point does. On drawn text, a press that moves no more than 3 px is a press. The selection after the release is one Shift
  and the arrows make (copy, replace in one Undo step, collapse). A load of the file, or an edit by the
  keyboard or the app, ends a hold where it is. A frame with the pointer and the column at rest works out
  nothing.
- How the open block reads the pointer. The editor takes every left press, also in the open block: its
  capture handler prevents the default so that a drag can cross blocks. The press pauses the caret
  blink. The text area gives the byte and the side of a soft wrap (`index_for_mouse_position`).
  The editor keeps them together until it sets the selection (`set_selected_range_with_affinity`).
  Only the head at that byte in those words can use that side. When a glyph starts inside a
  character, Kit places the caret at the nearer edge of the whole character.
  GPUI Kit finds the word or line in each block (`word_range_at`, `line_range_at`). On a drag,
  Kit finds which end of the unit to use (`SelectionUnitKind::snap`) and extends the selection
  in whole-note bytes (`extend_selection_range`). In the open block any move with the button held
  is a drag, also one back to the press's own place.
  A Ctrl+press on a link is the link's while the pointer stays within 3 px (the link handler's own test
  and allowance, `field::past_slop`). The keyboard leaving the editor ends a press; a move of the keyboard
  inside the editor does not. Of the text area's press the editor keeps: the end of the typing group, the
  end of a composition the input method left empty (Esc), and the window's own text selection held back.
  Outside the note's context menu targets, a right press in the text area moves the caret, and the
  text area's menu opens at release. A press in the room the text area keeps right of its rows (which the column
  clips) is the text area's press, as on its rows; a press in the host around that (the frame's padding,
  the scroll bar's lane) keeps the caret.
- The gesture walk compares clicks and drags in the note with the same gestures in
  `TextEditor::markdown_source`. `open_block_pointer_matches_the_text_area` checks glyph edges,
  joined emoji, combining marks, Indic conjuncts, right-to-left text and both sides of a soft wrap.
  The note omits Alt+press (a second caret), Alt+Shift+press (a column selection), touch and
  inline completion.
- After typing or a move, use the new line positions to bring the whole caret line into view.
  Leave one line above and below it where possible. Respect a deliberate scroll until the next
  edit or caret move. Ctrl+Home and Ctrl+End reveal their destination even at the same byte.

Let the session draft fill all the space left by the open columns. Keep the gap
between page columns at `L`. Use only the Lookup splitter between Lookup and the
draft. Closing Lookup gives that space back to the draft. Keep the draft controls
within the frame’s width and align the text to the left. When two minimum-width
columns no longer fit, close **All sessions** after a choice or when opening **Plan**.
Keep its place for Ctrl+\\. Leave a comparison open when the DM asks for one.
Keep the date field with its actions when the toolbar wraps.
Keep stored line breaks. Events and recordings follow the column width. Book prose keeps
`READER_MEASURE`.

Until the [autosave deadline](#keeping-a-draft), show muted Saving… with the busy icon.
Reserve room for the wider of Saving… and Saved so the controls beside it stay still.
Disk changes stop saving and offer **Compare changes** (see Keeping a draft). Missing notes show Not saved
with warning status in header (the rail says Notes not saved), the tone of their banner: the draft is safe and the DM has a choice.
A failed write stays an error. Rail conflicts say Notes changed, with Notes changed on disk on hover
and for accessibility.

Show the date and **Plan** above the draft. If the note has recordings, show the
count beside the date. Pressing it opens **Recordings**. Give **Last time** and
**Carry over** a row above the draft. Align the save state with the draft below the editor, with **Sections** and **Source** on the right. The title picker and **Record**
keep their places in the [page header](#preparing-a-session).
A saved note is the calm, usual state. `✓ Saved` is muted
(`document.clean`) on the session page and in the Notes panel, also just after a write. The
`Sections` icon button (`icons::OUTLINE`) opens a menu headed by the note's word
count (`623 words`, `NoteBody::word_count`: the words the parse shows, marks and link targets left out), and
its items are the note's headings (`NoteBody::headings`). Use the [outline's jump](#preparing-a-session).
A jump from either place selects the section for Pin, New section and first Play.
It leaves the live section alone. Both are read once
per revision of the words, never on a frame that changes nothing. Keep the button one icon wide.

Last time links the previous session and shows its recap on one line, with the full recap on hover.
Show the words and link labels without Markdown formatting marks. Keep the source
unchanged for Carry over. When another note shares that session's title, the link adds its file name
(`Session 1: The Bridge (Session 1 - The Bridge.md)`), as the list's second line does. The preview is the
prose under the last note's What happened, omitting link-only lines; then its newest processed recording's
Recap, the one source that carry-over reads too; then the note's first written line outside its title, date,
`Recap of last time` and `Plan for tonight`; with none of these, show the session link alone. While the
session is the current one and has no played fight, no open run and no live recording (a Day, Travel or
rest planned in prep keeps it; a fight moved into it, by a sync too, ends it, and the press checks again
before it writes), and the last session holds a part
to carry, use a quiet `Carry over` at `Read` height. Show what it adds on hover.
Keep it `L` after the last word while the session number fits. Otherwise start the next
line with `Carry over` and put the summary beside it. Hide the preview and its dash if less than one `Read` control width
is left. Limit the preview to `READER_MEASURE`. If the last note cannot be read, block Carry over
and say `Splat cannot read Session 1’s note.` Name the recap, plan lines and open threads
that will carry beside the button, or below the line if the column is narrow. Carry over
adds, through `Draft::apply_with_properties` and in one save, the recap as one embed line
`![[<note>#What happened]]` (or the processed recap under `> This draft was written automatically. Check it
against your memory.`, which the embed replaces once What happened has prose), the plan lines still to come
with empty boxes and the open threads, each below what its heading holds and never twice (the words go in at
a block boundary, and no other byte of the note changes), and the properties
`carried_from` and `carried_parts`. Carry the indented lines with their task.
Compare whole tasks only under their destination heading. The result is a kept line in the Session page's message footer (as
every result of that page, so the Last time line and the plan never move), success tone, naming only
what it added, with `Undo carry over from <session>`, which puts back the exact text and properties; its order
and its Undo's ticket come from the page's store (`Carries::record`). The result belongs to
the new note by its ID: another session or page leaves it, it shows also when the last session can no longer be
found, and any other change of the note's text ends it. A refusal shows in the same footer as a bounded
`Refusal` (`Nothing was carried over from <session> into <session>.`, its cause and its next step; an
unreadable note is an error, every other cause a warning). A part whose words open a code block they do not close is not
carried: the result and the hover name it (`Not carried: the open threads. A code block there is not closed.`)
and the other parts carry; with no other part left, the act is that refusal, its cause the open code block. A plan
line inside a comment is never part of the plan or Carry over (`plan_entries_in`).

On the Session page, draw previews in the formatted note. Each preview takes the place of
whole blocks at their original source range. Keep the note's full Markdown for jumps, headings,
edits and Undo. Preview text is read-only. Replace cannot change it. Show previews only for
the draft revision they came from. Refresh them when the draft, index, folder, plan or layout
changes. Reuse the result on quiet frames.

For a line that holds only `![[Note]]` or `![[Note#Heading]]`, show the note or section under a
muted `Small` line. Use the [Reader's boundary](#reader-parts) and put a link to the source one
`S` after `From`. Include the heading for a section. The link opens the session or note. In the editor, put **Edit link** beside
**Read only** or with the warning for a broken reference. It switches to Source and selects
the path and optional heading. Keep the embed marks, any alias and the original file intact.
Resolve the target with `ContentIndex::resolve_link` and read the words from the file. Show
one level of embeds. Keep deeper embeds as links. Also keep links for embeds in lists and
callouts, block targets (`#^id`), other file types and Library entries.

Show a compact warning for a missing or ambiguous name, a missing heading, a self-reference
or an unreadable file. When a session recap is missing, say
`The recap’s source is gone: <target> › <heading>. Link the session again.`
Keep the link in the Markdown. If the index has no match but a session at the specified path
has the heading, keep the link visible. A note with the same file name in a different folder
does not count. Use `Source` to edit the original link.

Mark the destination for new events and runs `Playing` while that session is in play and
`Takes new events` otherwise. Suggest the highest-numbered session dated today, then the newest session.
Opening another note leaves that destination alone. During play, a fight or a recording, use a neutral
footer to say where events from play go. The plan still adds to the open note. If the session numbers match,
name both files. `Open Session 18` opens the destination on Session.

Keep the live destination through renumbering, new notes and folder refreshes. If its file
disappears during play, leave the destination unavailable until the note returns or play ends.
A running fight with no session can take its first note if the DM creates it for today.

For a current note dated before today, `Play this one` and `Play it tonight` start play in place.
Keep the note's date, draft and any open recording consent step. Stop showing the date warning
for the session the DM chose to play. To change the date, press it above the draft.

Show Obsidian links inline. Use the [Reader's label](#reader-parts) for a bare creature ID.
In both Formatted and Source, hide a repeated template heading and its matching date
above the body. Keep dated prose visible, including a date that shares a paragraph with
the next line. Reveal the original Markdown when the caret or selection enters it.
Keep empty headings as prompts throughout prep. In the session the DM chose to play,
hide unused sections once the
note has words outside the compact plan. Show a heading while the DM edits it or a blank
line below it. Keep all headings in the outline and
`Sections` menu. Hide `Plan for tonight` when all its lines already appear in **Plan**.
When the section is closed, show a muted `Small` count. Keep the Markdown intact and show the
original lines in source. An empty note accepts typing immediately. Readers hide untouched
Personal notes help. Editors retain it. Keep all four edges of the note frame in view.
In an editor that fills its pane, put results for images, links, NPC drafts and spelling
inside the frame at the foot of the editor. Limit the results to 40% of the frame’s
height and let longer results scroll separately. Keep the frame and the tools below it in place.
Notes opens at What happened. On Session, the Ctrl+J hint names the destination
and gives Alt+Left for the return trip when it changes drafts. Explain when a form or
an interrupted session stops the jump. With no current session, show **Notes** and **Open Session**
without a date or save state. In **New session**, put **Title (optional)** first, then
**Number** and **Date (YYYY-MM-DD)** side by side when they fit. Put **Template** below them.
Preview the first headings and where typing starts. If a template cannot be read, show
its file name and **Try again**. Keep the other choices available. An unreadable
replacement continues to take the place of its built-in.
Align the fields, file path and actions with the heading in a single column. Above the
buttons, show the file path or the reason the action must wait. Put quiet **Cancel** before
**Create session**. Enter in a field submits the form. Escape keeps unfinished fields for
the next **New session**. After an edit, **Discard draft** replaces **Cancel** and offers **Undo**.
At creation, read the chosen template from the folder to pick up outside changes. The
Template drop-down starts at the last template used to create a session in this campaign,
including after restart. If it is missing, start at `Standard session`. After **Create session**, focus the editor.
Keep the template’s headings and order. Opening a note adds no heading or blank line.

Templates is a quiet header action. Its page names Templates and Campaign as owner, starts with the shared
quiet Sessions back action and puts New template… in the header. Hide New template… and clear list selection
while its form is open. Keep the list's help outside the form. New forms have `L` above the heading, the shared
heading's `XS` below it, and `Starts with the title line only.` below Name. Above the actions,
show the new file's path or `Type a name first.` Keep `Cancel` before `Create template`.
Once a name is present, use `Discard draft…` and ask before losing it. Escape in the field
keeps the name for the next **New template**. Enter or Ctrl+S in the form creates the
template and puts the caret in it.
For a built-in World type such as NPC, start with `# {{title}}` and describe the title, date
and time fields that World fills. Other templates start with the standard session heading.
When World uses a matching template, it replaces that exact heading at the start of the
body with the note title. Only sessions fill the number and campaign.
Built-ins leave one blank line below each heading.
A campaign template shows the same save state as a session note, **Source** and a quiet
**Delete** or **Go back to built-in** for a changed built-in. Its note editor fills the column above the footer and
scrolls inside its frame. A built-in template keeps `Customize` and `Read-only` within the
width of the text. It uses the same Markdown
and line spacing in the pane's scroll column, with no editor frame. Both show placeholders such as
`{{title}}` as written. Splat fills them only when it creates a note. With a blank title,
omit the separator only in the standard `# Session {{number}}: {{title}}` heading.
Keep punctuation in custom headings.

`Deleted “<name>”.` with `Undo delete <name>` appears in the template editor's message footer. In a narrow
window with the list alone, it appears in the list's footer. A campaign change or an edit to that template
ends the result.

### Links in a note

Every `NoteEditor` has one link picker (`moves::links`). Use it for session and event notes,
templates, World and Lookup notes, DM screen tiles, encounter notes and group notes.
It reads the campaign's notes from the content index and its Timeline events from the Timeline's
name index (`LinkSource`), never every note or event:
`find` ranks only the best rows (`ContentIndex::search_best`, 8; `EventNames::find`) and gives the count,
and a key asks for the rows in view only. The source holds both indexes weakly, so an old one is freed
when the campaign or the events are read again. A draw never makes the events' index: only an open
picker asks for it (`LinkSource::prepare`), so typing in a note with the picker closed costs no
Timeline work.

- `[[` opens it under the marks, where a link can go: not in code, inline code, HTML, a `%%` comment or
  the front matter. The words typed after them find notes, World notes, creatures, sessions, encounters
  and Library entries by name, heading or words in the note. They also find Timeline events by
  name. An event row says `Timeline · Day N`. A Day has no block in the Timeline file, so its row
  says `Splat only`. Rank titles and aliases before text hits. Show the matching alias and
  keep the spelling of an exact alias as the link label. Select a unique best name.
  Prefer a partial campaign name to a partial Library name in the same tier.
  When the best names tie, wait for the DM to choose a row. When typed words match only
  prose, select Create and leave the prose matches available. Up and Down choose a row.
  Enter accepts the active row. Show when the campaign is loading and give the total
  when the list shows only the best matches.
- A row is a FILE (`NoteKey`: id and path): two copies of one note, or two notes of one name, are two rows,
  each with its path. The link is checked before the pick: it must lead back to that file by the rule
  every link host uses (`ContentIndex::note_link`, the card's `Destination`). A link the vault reads too
  is plain; one only Splat reads (a book's entry, a file no name or path can name alone) says
  `Splat only` on its row before the pick. In a table the link's bar is `\|`. An event's link is the
  Timeline's own form, `[[Timeline#^<id>|<name>]]`, and reads back through the same rule
  (`Destination::Timeline`). Every reader of links (the resolver, mentions, the use index, the rename
  writers, the Timeline's own scan) reads a link's target, label and table bar by one parser
  (`links::Inside`) and knows an event's link by one rule (`LinkText::event`), so a World note named
  `Timeline` is never renamed through an event's link.
- A heading's part of a link is its words with the marks a link cannot hold (`#`, `|`, `[`, `]`, `^`)
  taken out (`link_heading_words`); the Reader's jump finds a heading by the same rule (`LinkHeading`), so
  every heading that has a word is linked as a heading. A block id (`#^id`) is a jump target of its
  own (`LinkHeading::Block`), never a heading of the same words.
  After `#`, complete headings and block IDs in a single matching note. Offer the first of
  repeated headings once. Explain how to link the rest with distinct block IDs. When changing
  a link, show the retained heading or block, offer Clear and check it in the chosen note.
  After creating a target with a passage link, offer to open it to check or add the passage.
  On a missing link, the hover offers to choose a destination.
  For a link starting with `[[#`, use headings and blocks in the current draft. Keep the spelling
  of a chosen block ID and the typed label after `|`. Exclude both parts from
  the suggested filename.
- `Create “words”` makes a plain note. **Create by type** filters the built-in and campaign
  types. Let the DM correct the name while choosing a type. Keep the label, type filter,
  active row and Place after a refusal. Keep each interrupted slash command’s name and
  Place with its line and command, even for a bare slash. Restore a cleared Place as empty.
  Show the destination and template on a second line at form width for a typed note or a
  slash command. Offer the same Place picker as New. Start with the World directory scope,
  then the source note's place. Ignore the directory scope for repairs or a note in Lookup.
  Splat plans the World note first, writes the
  link, then makes the file. Leave the caret after the link so typing continues the sentence.
  Until the caret or text changes, Ctrl+Enter follows the new link.
  It never writes over an existing file. When the file cannot be made, the picker says why and the
  original words and selection return. Redo cannot put the failed link back.
  A made note leaves a line under the editor, `Added “X” to the World and linked it.`,
  with `Undo add “X”`. The line keeps the edit itself: the words the link replaced and the range it
  wrote, carried through later edits in any view. Editing the link or reloading the host ends Undo.
  Before removing a new note or image, check the editor's revision,
  the link or embed at that range, the note or event that holds it on disk and the new file's exact
  bytes. A new World note must also have no unsaved edits or known duplicate ID. If a check fails,
  keep both and say why. Keep Undo available for a retry if either file cannot be read or if
  the target has unsaved edits or a duplicate. A confirmed change to the target ends Undo.
  Undo removes the file, puts the replaced words back and ends the editor's typing history, so neither
  Ctrl+Z nor Redo can bring back a link to the removed file. Never search the note for the link.
  Show the latest addition with the editor’s results. Keep older results and their own Undo buttons
  under **Earlier additions**. Fit the list to its results and scroll after four controls.
  Dismiss or the next addition clears
  a result whose Undo ended. For a mixed batch of images, give the number added out of the
  total and name each rejected file with its reason. List the accepted formats once.
- Ctrl+V embeds a clipboard image with no words. A list of local image files or one `file://` URL per
  line also goes in as images when every path names an existing PNG, JPEG or WebP file. A mix of URLs
  and other words stays text. Ctrl+Shift+V always pastes words only. The same rules apply beside the
  Notes panel when no other control has the keyboard. If the note, selection, cell or mode changes
  while a paste waits, cancel it. A paste puts the embeds over the selected
  words, else at the caret, else at the end of what the editor shows (`NoteModel::insert_place`).
  For a drop, show an insertion caret at the pointer. Insert at the release point within that editor
  (`NoteModel::drop_place`). Never replace selected text on a drop.
  All the images of one choice, paste or drop are one edit of the
  note: one step of Ctrl+Z. Two embeds are parted by the block's joiner (`NoteModel::joiner`): a space in
  a table or a list item, else a line break that repeats the line's quote marks, so a quote or a callout
  keeps them. An image's kind is read from its first bytes, never its name (`world::attach::Format`):
  Splat shows PNG, JPEG and WebP, and refuses another kind, or a file whose name says another kind, with
  the true reason. Each image is saved first through the campaign's one create path
  (`world::attach::save`: a free name, a temporary file, then a rename that never replaces a file) where
  Obsidian puts the vault's attachments (`attachmentFolderPath` in `.obsidian/app.json`), while the scan
  reads images there (`world::scan_reaches`: in the campaign, not hidden, no folder link on the way); else
  beside the note. A pasted image is named as Obsidian names one, `Pasted image 20261206153000.png`; a
  file keeps its name, with `-` for a mark that cuts a link (`|`, `#`, `^`, `[`, `]`). In a campaign
  inside a larger Obsidian vault, a new embed names the file from the vault root
  (`![[/Campaign/Art/map.png]]`). The leading slash requires that exact image in the campaign.
  In other campaigns the path starts at the campaign folder (`![[Art/map.png]]`). Existing unrooted
  links still read from the campaign folder. The reader checks every embed that
  `world::attach::embed_for` makes. The index takes the one image in (`ContentIndex::follow_image`), so the embed shows
  at once. Show `Saved “X” in Art and embedded it.` with the other additions. Offer
  `Undo add “X”`, which takes back the embed and removes the file only while it holds exactly the bytes
  Splat wrote (`file_batch::BytesPrint`: a byte-order mark or a line ending added is a change).
  When a text edit or Ctrl+Z removes or changes the embed, end Undo add and say where
  the image file remains. Offer **Show files** to open that folder. Keep both the copy and Redo. An image
  file the scan already reads is embedded as it is, with no copy and no line (Ctrl+Z takes it back); one
  whose path holds a mark that cuts a link is refused with the reason. A write that fails, or a place
  with no embed (code, a comment, the front matter), puts nothing in, and a warning line under the editor
  says why until its Dismiss or the next image. Files held over the note
  show its ring. Each editor keeps its visible bounds from the latest frame.
  The editor under the release takes the files, even when the last move was elsewhere
  (`moves::drop_held`).
- A heading with words under it keeps its fold control while it holds the caret.
  Align the fold controls (`Section: Clues`) at the left edge of the note, before each title.
  Reserve the same space for a heading with no body. A selection that starts on a heading
  keeps that inset when it opens several rows in one input.
  Each control is a Tab stop at least 24 px tall and wide. Its caret points down while open
  and right while folded. Ctrl+Shift+[ folds the
  section the caret is in under its heading and puts the caret at the end of the heading line; on a heading
  with no words under it, it does nothing. Ctrl+Shift+] opens the fold of the heading the caret is on
  (`note_editor::KEYS`, in the Keys panel as `In a note` on every page). Linux also accepts Ctrl+{ and
  Ctrl+}, the keys GPUI reports for these shortcuts on US and UK keyboards. A folded section shows its
  heading only, with one small gap (`S`) before the next heading. Each editor keeps its own folds
  for the open note. They are never saved. Each fold tracks the byte ranges of its heading and body.
  While a fold exists, the owner reads the headings once per change. It opens a fold if the heading line
  or the end of the section has changed. A fold hides rows only. The Reader keeps the whole
  note (its blocks, controls and their state, the find and the jumps), and the hidden rows take no room
  and are no Tab stop. A view hides a folded section only when it draws its heading, so a tile on that
  section still shows its words. Each view checks its selection against the folds when the words, the
  folds or the selection change. A selection in folded words opens the fold in that view alone. During a
  drag, the fold stays closed until release so the words stay under the pointer. Copy skips the words
  that were hidden during the drag, including in the Markdown copy. Cut keeps all the words it removes.
  Only the act
  that folds over a caret moves that caret, to the end of the heading line, so no typed word goes into
  hidden words. An edit, Undo or Redo that touches the heading line or the words opens it; words from
  the file keep a fold only where its heading line is found with the same words under it. Find counts
  every match and temporarily reveals only the sections around the current match, including in an
  embedded note. When the match changes or Find closes, restore untouched folds.
  A jump opens the folds around its target, then lands.
- `/` where a line or a word starts lists `Link a note` (the `/` becomes `[[`), then
  `Create NPC`, `Create location`, `Create organization`, `Create event` and `Create storyline`.
  Use the same five definitions in World’s **New** and **Give this note a type**.
  Each Create command asks for a name. Enter creates the entry and replaces the command with its
  link. Escape keeps the typed command. Keep each unfinished name with its campaign, note,
  entry type and, for Make storyline, its original task. Resume it on the same command after
  Escape, an outside press or a restart. In **Draft saved locally**, distinguish tasks by their
  unique block ID or by the whole task, including its substeps. Count completed and unavailable
  tasks too. If two tasks still match, ask for a different block ID or wording before starting
  a storyline. Reopen the chosen name at the matching unfinished task
  or unique command. If that place is missing or ambiguous, show the task and its session.
  Offer **Copy name** and reversible **Discard draft**.
  **Discard name** clears the field. Recovery never creates a file. Changing a name clears
  only its validation error. Undo restores the command and removes the unchanged file.
  The list also offers `Generate NPC` (a card
  with `Save NPC`, `Reroll all` and `Discard`) and `Image from a file…`. Enter on the name or Ctrl+S in a card control saves
  the NPC and links it at the command. The image command opens the system file chooser. The chosen images replace the
  command in one edit. Cancel leaves the command as typed. The command list uses compact rows
  (`MIN_TARGET`, 24 px) with room for nine commands. Keep the best-match count with its note search.
  The letters typed after the `/` narrow the list (`/generate n` too). Up from the first match selects
  the last. Down from the last selects the first. With only the `/` and no selection, Enter ends the line.
  `and/or`, `3/4` and a URL open nothing. On a line of its own, `/` also offers **Insert table**.
  Type `/table` for three rows and three columns or `/4x3` or `/table 4x3` for four rows and three columns.
  The first row holds the headings. Show the size once, beside the grid when it fits and in the
  command hint otherwise. The picker accepts up to 10,000 cells.
  Enter inserts the table. For an incomplete size show only the hint and leave the command
  as text. Escape keeps the command as text. Every note editor has these commands.
- Ctrl+K with words selected on one line opens the picker with a search field; the words selected are
  the words shown, and the search starts from them. White space at either end stays outside the link.
  If the selected words match only prose, leave the suggestions unselected.
  Wait for a choice or a change to the search before Enter can accept one.
  Over part of a link, the whole link is taken and keeps the words it shows. If the selection cannot
  take a link, keep it and explain the limit in the editor. With no selection, Ctrl+K opens
  **Choose existing** inside a link. At an unfinished double-bracket link or a Create
  command with a draft, it resumes the picker and keeps the text after the caret.
  Elsewhere it opens Lookup.
- The picker holds the range typed, by both ends. Escape, a press outside, a new line, a caret moved away
  or a change the DM did not type (a sync, an outside edit, the app's own write) closes it and leaves the
  words as they are. A pick is an exact edit (`Exact::Pick`): when the draft's words changed since the
  row was drawn, the draft refuses it and no word changes. While an input method composes, Escape and
  Ctrl+K are the composition's.
- While the NPC card is open, Tab and Shift+Tab in the note go to its first and its last control
  (`links::tab_in`). Inside the picker (the card, the Ctrl+K search field) Tab and Shift+Tab stay inside
  it until it closes. Escape or a press outside hides the card. **Resume NPC** brings the draft
  back at the caret. Explain when a link cannot go there. When a resumed link follows a word
  or sentence in prose, include its separating space in the same Undo.
  A name edit clears its validation error and keeps any file error. `Generate NPC` in the same note brings
  the NPC back at the new command, even after a restart. Only `Save NPC` or `Discard` ends the draft.
  After Discard, show `Discarded the draft of “<name>”.` and `Undo discard of <name>` below the note.
  All editors of that note share the result until Undo, a new roll for that note or the end of
  the session. Undo restores the exact card, including changes to the name and the parts.
  Reopen it at the current caret if a link can go there. Otherwise keep it for `/gen`.
  Undo creates no file and inserts no link. Only held cards go into draft recovery.
  The DM can hide the NPC reminder or the discard result in one editor. Typing
  `/` brings it back. Hiding it keeps both the held card and any available Undo.
  A press on no control of the picker leaves the keyboard where it was.
- The written link is one step of its own: one Ctrl+Z takes it back, and leaves the marks and the
  words as typed.
- `NoteHandle::insert_link(key)` is the one way to put a note's link in a note from elsewhere: at the
  caret, over the words selected on one line (they are the words shown), or, at rest, at the end of what
  the editor shows (`NoteModel::insert_place`: a section tile's own section), by the same write as a pick.

### The session's plan

Use one **Plan** heading with its count to open and close the plan. Give the plan
its own column before the draft if at least `READER_MEASURE` is free there.
Otherwise expand above the draft. Below **Last time**, measure the heading, Add strip,
fields, rows and footer together. Use only the height they need, up to 62% of the shared
space. Leave ten lines of prose and the note inset where both fit. At short heights keep
the controls usable and scroll the rows. With event details open, **More note space**
lowers the cap to 48% and **More plan space** restores it. Keep the heading, Add strip and
any rest question
above the scrolling rows. The Add menus can extend over the draft inside the page.
Opening Plan gives **Fight** the keyboard. The **Scene** field takes it when it opens.
Use **Rest** to choose a reminder in the plan, a Timeline entry or a rest in play.
Under **More to add**, group Day, Travel and Major event under **Add to Timeline now**.
Mark **New encounter** with an arrow and name Encounters in the hint. Mark
**New group** with a plus. The group editor opens in place.
Keep Plan open across panel and session changes. Show unfinished groups and scenes
on their own note.

Stacked Timeline says Events.
Each row has an icon, link and second line, with a main
action on the name line, fixed right-aligned action slot and separate menu slot. Row fields open in place,
align with the name and use Timeline form parts. A caret and accessible expanded state mark open rows.
Leave `XS` above each row and before its bottom hairline. Extend the hairline to the draft’s
edge. Keep controls clear of the scroll bar lane. New events stay closed with kind as title.
Open rows show Title and Notes. Duration and place stay on Timeline.

**Encounter checks** (F9). With a marked table in the campaign, a Travel row without checks offers
`Roll for encounters` on the Plan row and in its menu on Timeline.
Show why a roll cannot proceed beside `Cannot roll`. Day and Travel keep
`Add to notes` in their menus. A closed Day without extra facts uses a divider. The new block starts with `Encounter checks`
above the table's `menu_button`. Follow the button with `· 1d20 each day` (or `each watch`, `every 4 hours`).
Keep a result line below it, then one line for each check. On the plan **How long** and its range come first, `M`
above the label, so the results follow their table directly (Timeline's own field above serves there). Dice words that move to a line of their own start with the words, never with `·`. On the plan the
block comes first in the open row, before Title and Notes; a Travel row without it is as before. Focus goes to
**How long** when the journey has no length, and while the block shows, the event takes the length on Enter or
when the field loses focus, not on each key; the lines follow the words as typed. Every other event's **How
long** changes the event on each key. One check at each whole interval from the start, and none at the end; an
empty or unread length gives one line, `This journey`; a length of zero gives none. A line is its clock name (`Day 3`, or `Day 3, 08:00` for
a watch or hours), then a secondary `Roll` with the dice icon and an `Enter a roll` number field; `Roll all N`
follows when two or more wait. A result shows its number and words, a quiet `Clear` at the line's end, and,
for each encounter or group it links (at most three), a quiet `Plan “<name>”` at the text edge, or the status
`In the plan` while the plan has a row still to come for it. A result whose offset is no longer a line stays under
the muted `Outside this journey now` until cleared. The table menu lists the tables by name, then `No checks`,
which waits with `Clear the results first.` while a result stands. With several tables the block starts on the
table of the latest journey with checks, else on `Choose a table`, and `Roll` waits with `Choose a table first.`.
A journey of more than 31 checks says `This journey has N checks. Split it into shorter journeys to roll them
here.` Show the last result under the table with `Undo checks`, `Undo roll` or `Undo clear`.
Choosing a table offers `Undo change to table`.
Choosing `No checks` leaves `Undo remove encounter checks` in place of the block. The plan and Timeline
show the same result from the journey's event. Changing pages or editing another journey keeps it.
Undo restores only the table and rolls. The Timeline book owns the length being typed on either page.
Leaving the page gives it to the journey, as a loss of focus does. The block and its offers are the same on the plan's Travel
row and on Timeline; there, the offer asks the plan of the journey's own session, and after a roll the detail scrolls
least so that the result and the lines under it are in view. `Plan “<name>”` is a note act through `Draft::apply`
(`Apply::Now`): it writes `- [[<name>]]` with the hidden mark of the journey and the check (`<!-- splat:check … -->`,
F9) into the note of the journey's session, before the first plan line still to come; a fight that the note's words
already have to come gets no second line. R26: a press on Timeline never changes the Sessions page's selection, open
draft, scene results or open event. When the journey's session is the open one, the act goes through its draft; a
draft that waits for a move or a choice refuses (`Plan line not added. Session N’s note needs a choice first. Open it
in Sessions.`). Another session's note is written on a draft of its own, through the same checked path. The act says
`“<name>” is in the plan.` and offers `Undo add <name>`. The result belongs to the object of the act, the
campaign, the note that took the line and the journey (mechanism M1): it shows in that session's plan footer and in
Timeline's list footer, newest first among their results, whatever session the plan shows or the journey is in now
(round 27 FE7). Several plan lines stand side by side; each then names its session (`“<name>” is in the plan of
Session 1: Road.`, `Undo add plan line for <name> in Session 1: Road`). When a line reads like another (the same fight
in a session of the same label), the entry keeps, from its act, what tells it apart: its journey's label, then a
number, joined by the middle dot (`Session 1: Road · Travel`, `Session 1: Road · Travel · 2`); the Undo's fit keeps that part whole, and no label holds a file path. A new
plan line for the same note and journey replaces it; one for another note or journey never ends it. It ends when the
note changes after the act (an edit, even one typed and deleted again before a save; a save with other words; an
outside change; a discard), when the campaign changes, when the session's note leaves the folder or moves to another
file, or at its Undo; the act's own write and a later save of that same write keep it. Nothing brings an ended
result back. The Undo acts only on the file the act recorded (its path, its session's id and the words the act left;
ruling R45); it never follows a moved note or chooses between two files. In the selected session's draft the Undo
changes the draft and is done; a save that then fails is the note's own fault, which the note's warning says (with
`Try to save again`). Anything else is a refused Undo, a typed answer (`Refusal`: the act not done, the fight, the
session named at the act, the cause and one next step, by hand) kept on that result: `The plan line for <fight> was
not removed from <session>. The session note changed on disk. Open that session’s notes and remove the plan line
there.` Its tone is its cause's (R41: an unreadable file, or a draft of its own that could not be saved and was
dropped, is an error; a changed, missing or replaced file, or unsaved words with a changed file, is a warning). The
answer is the line's first words, in both readers' footers, never in the journey's block. Once refused, the line's
Undo is not offered again. The answer ends at the next plan act on its own note and journey, when that note no longer
holds the line (the DM removed it by hand, seen when the note's words change), when its journey goes, when its note
leaves the folder, or when the campaign changes; an act on another object only moves it down (footer order, ruling
R42). `In the plan` takes the place of the `Plan “<name>”` line of the check the DM clicked. Each offer's place is one
control high, so nothing moves when the message comes or goes, and no reserved band stands before Title. Splat rolls and offers; it never plans or starts a fight by itself. The Add strip stays directly below Plan, above
messages and scrolling rows. Fight, Group, Scene and Rest stay visible. The compact
`More to add` menu holds Day, Travel and Major event. Keep the strip on one line. The Rest menu
offers both lengths in each of three groups. `Plan long rest` and `Plan short rest` add unchecked
scene reminders in the selected note and leave any open Scene field alone. Show
`Reminder added.` for a planned rest and `Scene added.` for a typed scene. Name the reminder’s Undo
`Undo add reminder “Long rest”` so it is distinct from the Timeline event’s `Undo add Long rest`.
`Add long rest to Timeline` and `Add short rest to Timeline` add an event to the selected session.
When the party rests with its note open, tick the first matching open reminder. This is a normal
checkbox edit in the note. Undo on the event leaves the note and the sheets alone.
Only `Rest party` applies a rest in play. Show why it cannot act on another session.
Timeline measures the [Add to picker](#timeline) with its buttons.
It stays in place when messages or rows change. Empty plans show one muted line below the strip. Add-strip messages stay below Add. In notes ends at the button
text's inner edge.

Opening a planned fight or group shows only that occurrence in that session. A played fight with
an outcome uses the outcome and round, such as `Party won · Round 1`.
A planned fight's summary ends with its difficulty in the one form
(`5 party · 2 × Ember Cultist · XP 400 · Low (up to 2,800)`), and it keeps its lines as Q-s says (R39): `5 party`
gives way first, then the limit, then the XP number, then the members from their end, and a journey's day last; the
word never gives way (Encounter difficulty, above). Every `·` on the row, the summary's and the form's, has the
same blank on each side: the font's own spacing around `·` is uneven, so the row moves each `·` by whole pixels. The
opened row's `Read encounter` line does not say the difficulty again. A fight with no word because an input is not
known ends its row with that, and whose, in the word's place: `XP not known: Nameless Thing`, or `Level not known:
<name>`; with more names, the first and `and 2 more`. One exception (R31): a plan row whose every creature shown lacks its XP already says whose in its summary, so it ends with `XP not known` alone (`5 party · 1 × Nameless Thing · XP not known`); a creature with a known XP beside them keeps the names. Where the row has no room, the first name shortens from its end
(`XP not known: Namel…`) and goes only when no letter of it fits (X1); hover and the accessible name keep the whole. The names come from `Scale::weigh`'s typed answer
(`Difficulty::missing`). The encounter editor, where the DM can repair the cause, ends its line with the names: `ROSTER 6 · XP not known: Nameless Thing`, or in the tab row below 760 px, where the word
would be. Without room the names shorten from their end (`XP not known: Nameless Th…`) and go only when no letter
fits; hover and the accessible name keep the whole reason. A roster member whose sheet cannot be read is named by its
file, and a reason with no name known still shows (`· Level not known`). A running or played fight's row shows its status, not a word.

The first upcoming fight gets primary Start fight when no run is open; later fights use secondary. Use Start
fight here and in Encounters. Saved unfinished fights offer Resume, including timeline rows whose run
is not a planned note link.
Find a timeline row’s saved run by its run ID among all unfinished runs. For a planned encounter, use its
saved source ID. For a legacy run without a source ID, use the Encounters matching rule: remove the
` · saved …` suffix and require exactly one encounter with that name. The plan also requires exactly one
planned fight with that name. Delete the saved run stays in the menu. Start another fight is available for
planned encounters with a saved run, including legacy runs without a source ID. Open fights use a status link. Planned, played and running
summaries use space below actions up to the menu. Keep summary parts and Ended · Round 1 whole.
A line never ends with a separator: the `·` moves to the next line with the part after it. Group summaries wrap between members, never inside a
name, to at most three lines, then shorten with full hover text. A flagged group's summary wraps the same way and
shows every fact, however many lines it takes. Plan and Timeline share fight summaries: open fights show round as a run status link
without Paused; ended, named and custom results keep stored words. Played fights show result and last round
once on line two, then final party HP in a grid of two or three first-name cells in the party bar's order
(players the party no longer has come last), a Log fold and links to Whole run and Timeline. Under them is `Where`, the Timeline detail's own field on the same event: typed here
or on Timeline, it is one value, saved as any event edit is. Hover keeps full names and conditions; Remove stays
in the name-aligned row menu. A title and its arrow toggle the same row with one Tab stop.
Open a planned fight or group in place to read its members. The row menu puts
actions before moves, then editing, with removal last. If a fight cannot start,
keep the DM on Plan with the reason and **Open Encounters** in the footer.
The planned fight's `Edit encounter` opens that encounter, by
its ID, in the editor, whose `Back to session` returns to the session it came from, through the Session page's
own guards. The way back belongs to that route: leaving the editor another way (the rail, another page) ends it,
and the editor then says `Back to encounters`. It is blocked while the editor holds unsaved words. When the
encounter's file is gone or now holds another encounter, nothing opens and the Session page says `This encounter
is no longer in the campaign. Open it from Encounters.` When the DM opens a played fight's row, the plan scrolls
once, at that act: just enough that the row's fields and the next fight's primary action are both in view when
they fit together; else that action at the pane's bottom, with as much of the row as fits above it.

**Rewards (F7).** A played fight that ended keeps **Add rewards** on its row
beside the menu. Let the title wrap as needed. It writes one block at the end of
the `Loot and rewards` section (`sessions::section`; the heading `## Loot and rewards` goes at the end of a note
that has none): a list line with the fight's
Timeline reference, then an XP line and the loot lines: the encounter's, each downed creature's and each standing
creature's that the DM rolled, a roll's
results in its place and a roll not made as `(not rolled)`, as `Copy loot` words them. Plan, History and Run show the same `Include XP` choice for the fight and
destination. Until the DM chooses, use the newest known award in the note or an earlier note.
Include XP when there is no award or a newer note is unreadable. The XP comes from `Scale::weigh`; a creature at 0 HP whose XP is not known is named on the
line, and its amount is left out of every sum. The result is in the plan's message footer, newest first, and names the
fight: `Rewards for “<fight>” added under Loot and rewards.`, the XP choice, `XP tonight: <sum> for <n> fights.` from the note as it stands, and the
loot rolls not made and the awards not known. The result is kept by the note's ID and the fight, and shows while
its block is the complete, unchanged list item that the act wrote (whole lines, from the start of its first line to
the end of its last). The note's draft keeps one rewards record: the file's exact bytes before the first Add, and
the blocks that stand, in the order they were added. Each Add and each `Undo rewards` writes the file from that
record (`rewards_file`): those bytes with the standing blocks put in, as Add puts them. So Undo works in any
order, and the last one puts back the file's exact bytes, line endings too. No act searches the note for words to
take out. Any other write of the file ends the record: typed words that are saved, another act (a scene, a plan
line, an event-link update), a reload or Overwrite. After that, `Undo rewards` writes nothing, the footer says
`Rewards for “<fight>” not taken back. The note changed after they were added.` once, and the result and its
Undo go. An Add whose save failed waits in the draft; the later save that writes it is the Add's own write, so
its Undo still works. The act reads its new words again before it writes,
and writes only when they hold the fight's one block under the heading; else it writes nothing and the footer says
why, after `Rewards for “<fight>” not added.` (a code block that is not closed is named). A fight link with an XP item counts anywhere, including a callout.
Inside Loot and rewards, count a bare link or a link with loot below it, even when the DM extends the title.
Elsewhere, show a nested list without XP for review. It may be a story or moved loot. Show the first
item and let the DM add a separate award without changing the list. Do not infer an XP default from it.
A recorded fight says
`In notes` (`design::status`, `icons::OK`, `document.saved`) in the action's place, in muted words in the opened
row, or as the last line of the row's menu. Splat reads the note's Markdown blocks: text in a code fence is never
a heading and never a block. Scroll the note to the block after adding rewards. A run that cannot be read blocks the act
with `Splat cannot read this fight’s run, so its rewards are not known.` under the row.

Run, History and the plan share the same rewards command and Undo. Use the fight’s Timeline event
to find the session. When the fight spans game nights, `Choose session` offers the sessions it belongs
to. If exactly one already lists the rewards, show that note first. Otherwise wait for a choice.
Only `Add rewards` writes there. Run and History leave the active session, the caret and unsaved
words in place. Stop if the event, session file or saved fight cannot be
identified, or the saved rewards differ from those in the open fight.

Show `In notes` for the existing block, including after a restart. Show the XP recorded in the
note, including an omitted or adjusted award. Report a changed XP line. An omitted line says `No XP`.
In History show the saved XP and loot, including pending rolls, with Copy rewards and a link to the session.
With Undo add rewards focused, Ctrl+Z and Space undo the award alone. Rolling loot
again leaves that block alone. Before Add rewards, say how many loot lines it will mark as not
rolled. Compare the recorded loot with the current fight. When they differ, say so beside the
status and offer Open session note. Keep Undo add rewards available while its result lasts.
Show `In draft` for a pending reward write in the editor. Follow its
save state through a retry. A failed write to a closed note leaves no queued action. Offer
`Undo add rewards` for the same result as the plan. Opening another note keeps this Undo.
Recheck the note and its file before restoring any words. Restart ends the Undo.

An act that changes a session note's words goes through `Draft::apply`, the one path for a note act: it is for one
session, by its ID, and the file must still hold that note; it reads the file first, changes one fragment, and its
Undo lasts while that note's words are the words it left, with no time limit. The Undo follows the note when it is
renamed, never a copy. A fragment that waits in the draft, unsaved, is taken back from the draft alone. A new act saves at once; with unsaved typed words and a changed file it writes nothing, and its place says
`The note changed on disk. Choose in the note first.` Save typing first, then write the picked link, summary or removal in full.
Show its result with a named Undo under Plan, or below the draft when Plan is closed.
Bring new rows and inserted text into view. Undo can restore the previous bytes only
while the file still holds the change. Keep picker and summary insertions in the
editor's typing history as well.

A Timeline event's plan row has one recipe for every kind (`EventRow`): its name; then its second line, the same
facts in the same places on every row: the day (`Day 3`; a Day row's name already says it), then the event's own
facts (its kind when it has a title of its own, its length, its place, a length the clock cannot count in the
warning colour), then its state (the open run's, as a link back to it; a paused run's; a played fight's; else the
event's result), then a long rest's ruling as a status. Its actions stand at the right: one action, then its menu.
A planned fight's row (`FightRow::second`, the encounter tile's too) keeps that order: the day it is played on
(`Day 2 of Road to the ford`) first, then its roster and difficulty; a paused run's state takes the whole line.

Fight and Group write the file path and use the name as the link label. The plan accepts a campaign path
with or without `.md`, an ID or a unique name. The row shows the current name. A repeated fight link
adds another occurrence. A group appears once. A duplicate ID stays ambiguous even with a path.

A task line in the `Plan for tonight` section (`sessions::section`) that links no encounter and no group is a **scene**: a plan row in the
note's order among the fights still to come, also a line that the DM typed before scenes existed. A nested or
plain list line gets no row. Keep a full 24 px target for a scene checkbox inside the scroll mask.
Name it `Not done: <words>` or `Done: <words>`. Click or Space changes the task mark.
Its words are drawn at a plan row title's size, `Type::Body`, at every window size, with
the Reader's links and emphasis (`row_words`), one `XL` line each. A one-line scene's words
start as far down as a one-line fight title's glyphs, which sit centred in their link's `XL` target, so the
scene's first line is a fight title's line and its second line sits at a fight row's pitch, measured on the
painted words; a link opens its entry in Lookup. A done scene's words and links are `muted`, and a
link keeps its underline. No row changes height for a state. When the words link World entries, the
second line gives each entry’s kind, status and place
(`NPC · alive · Ashfall Keep`) in `Type::Small` `muted`; when its words link a name that no entry has any
more (a name that two entries share is not gone), it says `Not found` in `Type::Small` and the warning tone, as
Lookup and World say it, where the row has room, so no row changes height with its state: on the second line
when the entry had one when it was last found; else after the warning mark at the end of the words' own line,
the words giving up whole words first, with the whole words on hover. The action place is empty until the scene is done; then,
when its words link World entries of the campaign, show a quiet
`Add to Log` before the row menu at every width. Offer a choice of entries when several take a Log.
Show the path beside matching names. Let the words wrap.
It opens Lookup on that entry with
the Log field open, filled with the scene's words outside its link and selected, so typing replaces them and
Enter keeps them. If there is already a draft, show the choice of Log lines first. The Log
line names the scene's own session, also when the DM adds it while a later session is played (then with no
day). The field shows the stamp its Enter writes (one function), and a rename of that session's note while the
field is open renames both. Once that entry's Log
holds a line that links this session's note, the entry's facts end with `Logged this session` on every row of
that entry: a Log line does not say which scene it came from, so it is a fact of the entry, and `Add to Log`
stays where it was for another line. The folded **World changes** list shows each
Log line for the session once, including those for entries outside the plan. Link its owner.
While no run is open, the menu offers `Start fight` first for each linked NPC or creature,
blocked as the editor's is. After any moves, **Edit scene** selects the words in
the draft without the checkbox. For scenes with the same words, show the first nested line
or a number if needed. Keep that detail in action names. **Remove from plan** comes last.
Show how many nested lines it removes with the scene. Its footer result
offers `Undo remove <words>`. Changing sessions keeps this Undo with its note. Plan counts all rows, including completed scenes.
The plan preview hides
scenes along with link-only plan lines and counts them with the session’s Timeline events (`1 fight, 2 scenes and 1 event, in the plan`).
In a mixed plan, scenes fold first to keep the next fight and its primary action in view.
A plan with only scenes scrolls to the first unfinished scene on opening and never folds them. Each row counts as it is
when closed: when the closed rows, with the scenes, do not fit the pane, every scene folds. Opening details or a Log leaves the scenes in place.
A result or the Scene field never changes the fold. Keep the heading at one height.
When scenes fold, show an `N scenes` fold heading above the Add strip.
The whole row is one button that reports its expanded state. A press opens the scenes
in place or closes them again. The choice holds
for the session. Show scene results and refusals in the plan footer.
**Scene** opens a text field at the end of the plan, with **Link a note**, **Add**
and **Close**. Block a blank Add and explain how to proceed. With words, Enter
or **Add** writes `- [ ] <words>` at the end of the plan. Keep the field ready
for another scene and show `Scene added.` with Undo. Escape or **Close** parks
unfinished words for the same session. Check the exact line before
changing it. Show a refusal with the cause and next step
until the note's words change; a save that failed is the error `Notes not saved.` until the note saves. An act
whose save failed keeps its Undo.

Use `kit::key_list::ORDER_KEYS` for the plan, encounter roster, group members and Timeline.
Use `move_item` for the Move up and Move down menu items in the plan, roster and groups.
Show Alt+Up and Alt+Down beside the commands.

A plan row changes its place in the plan (`sessions::plan_order`): Alt+Up and Alt+Down on the row (its menu
button has the keyboard), `Move up` and `Move down` in its row menu (`icons::MOVE_UP`, `icons::MOVE_DOWN`, before the
last item), or a drag of the row (`kit::drag`), all through one function (`move_plan_row`). An event moves
among the session's events, in story order (`Book::place_after`). A scene, fight or group with a plan item moves
among the plan's items, through `Draft::apply` with `Apply::Now`: an item is its whole Markdown list item, its
line and every indented line under it (`item_span`), and a move puts the items in their new order and changes
no other byte (blank lines and text between items stay where they are). Two rows with the same words are two
rows: each is known by its words and how many rows of those words come before it. An item that Splat cannot
bound (a nested item, or one that the next line may continue) stays put. A group mentioned only in prose has no plan item to move. A row moves only within its own part: a drag shows no mark over a row of the other part,
and the first and last rows of a part have no `Move up` or `Move down`. Held over a row, a drag from above marks
that row's bottom edge and a drag from below its top edge; the drop puts the row there. The keyboard stays on
the moved row. A move says `Moved “<name>” up.` (or `down`) in the plan's message footer, with `Undo move
<name>`. A note move restores the note's earlier bytes only while the file holds the bytes the move wrote.
For an event, the plan and Timeline show the same move and Undo. Undo restores the story order only
while the moved event and the order are as the move left them. An edit to another event stays.
If Undo fails, keep the move and its result. In the plan and on Timeline,
start the refusal with `Undo failed.`, then name the row that did not move back, the cause and the next step.
A later move in the same file ends the earlier move's Undo.

`Remove from plan` removes one fight or group link and keeps the words around it. A fight's row
removes its own link. If that line changed, the page says `<name> was not removed: its plan line
changed. Try again.` Save any typing first, then write the removal. The plan footer says
`Removed “<name>” from the plan.` and offers `Undo remove <name>`. The result belongs to this session's
note and ends at Undo, a change to the note or a campaign switch. Editing another session or a
Timeline event leaves it in place. Undo restores the exact bytes only while the note holds the
bytes the removal wrote. If the removal is still waiting for a save, Undo puts the link back in the draft.
A timeline event's row menu says `Delete event`, not `Remove`: it deletes the event from Timeline, not
only from the plan, and keeps its Undo. Deleting a timeline event names it by its state or result, `Removed “Bridge Ambush”
(Round 2 · Paused).`, and, when another row of that name stays in the session, says so: `The other “Bridge
Ambush” and its result stay.` The book owns that message and its `Undo remove <event>` (the event as the message names it), on the plan and on Timeline,
and they belong to the removed event. Name and link the session notes that still mention it.
Opening a note, changing sessions, editing a different event and deleting another event leave this
Undo available. Do not restore a duplicate event or a second copy of a linked run. Explain a refusal.
Encounters and the plan share a named Undo for each deleted run file in this campaign.
Unrelated edits and deletions keep it. Undo restores the exact bytes and refuses to replace a new file.
Check the displayed path, run ID and file contents before deleting a run. If several files have
that ID, name them and leave them alone.
On the plan, deleting the saved run replaces that event's removal message while the run result
is available. Timeline still offers Undo. Restore the event after its previous neighbour.
The book keeps one result per file and event for Add, a move, a rest ruling, a change of Kind
or Session, or a change to encounter checks (`Book::results.acts`).
Each view uses that result's ticket. Undo add removes the event without offering Undo remove.
The plan and Timeline each show the newest Add that still applies. Trackers and Recordings show
the book's result for an event they added. Each Add stays until the next act on that event or a change
of that event in `Timeline.md`. Editing another event, changing the selection, session or page, and
the passage of time leave it. At the press, Undo add looks at the event in
`Timeline.md`: when it changed there, it removes nothing and says `The event “<label>” was not removed from
Timeline.md. That event changed on disk. Check Timeline.md first.` until the DM's next edit. Every Add result
comes from one function: `<event> added to Session 2.` names the session it went to; a restoring long rest
then says `Everyone starts the next fight at full HP in Splat.` Timeline lists every session, so its result names only
the event. A Timeline event's link update uses the Library's words: `Links now say “<name>”.` with
`Undo link update`. Show the recording count beside the date.
For saved runs with the same name, add the session name. Add a date for runs that still
share a name or have no known session. Same-date copies also show time. Such rows omit Saved … so time appears
once. When the second line is too long, its `Last:` part gives up whole words first (`Last: 1 damage to
Kestrel…`), and goes when no word of it fits; the save time stays whole. Hover keeps the full line. Resume has
the run icon.

Recording a rest in Session or Timeline leaves starting HP and sheets alone. A long rest shows
`Starting HP unchanged` or `Full starting HP` with the same icon and colour in both lists.
In either form, checking `Count for starting HP` gives the rest a place in its session's starting HP calculation.
An entry recorded as history leaves Continue fight available. `Ignore for
starting HP` leaves its place alone. Undo restores both the ruling and the order. Keep that
Undo until the next edit of that rest. An unassigned rest cannot affect HP. Explain this once in the form.
On Timeline, put the result in the event footer.
When the session changes in a fresh Setup with sync off, update only automatic starting HP that
still has its original value. Keep encounter overrides and corrections. The run owns one step,
`Starting HP changed with the session.`, with Undo until the next step.

Resuming a saved Setup after a restoring rest starts party HP full, says `Party HP is full after the long
rest.` and offers Use the saved HP. Splat made that fill, so it is no Undo step: the header keeps the step before it,
or `Nothing to undo`, and Use the saved HP is the one way back. Every kept Undo state gets the same full HP, so Undo of
an older step never takes the rest away. Use the saved HP is its own named step: the header then says
`Undo: use saved HP`, and the same place says `Party HP set to the saved values.` with `Undo use saved HP`, which
gives back the full HP. A message's Undo names its step, as every other message Undo does. Combat retains saved HP; the rest message names those fights. A run started after a
restoring rest with no fight since logs `Party HP is full after the long rest.`, and its saved row says `Last:
full HP after long rest`; `carried over` is only for HP from a fight. Every `Last:` value that Splat writes
starts in lower case.

### Party bar

During play, place the party bar below the Session page and above the bottom notices.
Use the page surface, the panel’s hairline and one `Read` row. Starting play or recording
keeps the top of the note in place.
`Party` stands in its own Label column, as `Add` does on the plan's strip. Each item is a 24 px portrait, the
player's first name in `Small` text colour, an `hp_readout` at `Numeral` over `Small` with its `hp_bar` along
the item's bottom edge, temporary HP with its shield, the run's `Bloodied` or `0 HP` icon, word and colour, then stats in `Small`: a muted label, a space and
the value, in the Party list's order `AC`, `PP`, `Ins`, `DC`. `DC` is left out for a player with no spell
save DC. Items sit `M` apart, with no boxes. All items show the same number of stats; when they do not fit,
the optional stats (`PP`, `Ins`, `DC`) drop from the end, down to
`AC`. Then the portraits go together, and then `AC`: AC answers "does a 17 hit?", and a portrait repeats the
name beside it. HP and temporary HP always stay. The exception, when first names and HP still do not fit: the
names shorten to the shortest distinct prefix (`Bra.`, `Bre.`). When first names match, include
enough of the surname to tell the players apart.
Keep the full name on hover and in the accessible name. If that does not fit,
initials stay and the HP state keeps its icon and colour without its word (the word stays in hover and the
accessible name). No item is ever cut off: when even that does not fit, the items that fit show whole, and a
muted `N more` names the rest, with HP, on hover and in its accessible name. Keyboard focus and
hover show the same preview above the bar. Click, Enter or Space on `N more` opens a menu of
those members with their HP. Choosing one opens the character on Party.
A member’s preview shows the full name, then HP, AC and DC, passive scores, conditions and
the source on separate lines. A manual member’s last line says `Made by hand`. Only linked
sheets show a fetch time. Give each character their own last successful read and any read failure.
For a manual member at their own maximum, omit `from the sheet`.
Use `Mixed HP` when manual values and linked sheets both supply HP.
Keep the source of HP from a fight or rest with the HP. Say `after the long rest` for
restored HP until that member fights again. If only some members still use the rest, or if an
open fight and earlier fights both supply HP, the group status says
`HP sources vary by character` or `Mixed HP`.
Hover fill and the 2 px focus ring use `RADIUS_CONTROL`. Tab reaches each visible member and
shows the same facts as hover. Click, Enter or Space opens the member on [Party](#party).

The source status (where the numbers come from) is measured by itself, after the items are fitted. It
stands before Hide the party, `L` after the last item, whenever the room the items leave holds it, at any
level. When its full words (`After Bridge Ambush`, `Oldest sheet read 2 h ago`) do not fit, it shows a short
form (`This fight`, `Last fight`, `Long rest`, `Sheets`, `No sheets`); hover and the accessible name keep the
full words. It never takes room from an item, so it never moves one.

Outside a fight the level fits the words in view. While a run is open, the level may drop when the words
in view need it (a `Bloodied` word, temporary HP), but it never rises again until the run ends, and no
item narrows, so nothing moves back when a player is healed. The held widths are measured again at the
held level each frame, and dropped when they would hide a player who shows without the hold; the
held level stays, so the hold never hides a player. A change of bar width (the window or the rail) or of the party
measures again. The bar keeps this in its own state, keyed to the run, never in
the party data.

### Timeline

Use one column in story order, a hairline spine, and an icon and word for each kind.
Number days from the campaign clock. Show the session on the first of consecutive
filtered rows for the same session. Keep it in each row’s accessible name. When the
first whole row continues a group, show `At top · <session>` in the page header.
Mark the first unassigned row after a session `No session`. Always name each session
of a fight that continued across sessions.
A journey can change the date without adding a Day heading. Before the first Day, explain that
earlier events are outside the clock. Offer to insert Day 1 before them if no Day exists.
When the first Day follows earlier events, offer to move it to the start. A list at least
340 px wide shows known start times such as `09:30` aligned at the right of the time column.
Day headings have no time. At 600 px add the first line of Notes at the right.
Show link labels and omit heading and list marks. Allow `S` for the gap before details.
On wide displays put Notes beside the form. Let the preview grow with the remaining width,
up to two `LIST_MEASURE` widths for the whole list.
In narrow windows the form replaces the list and its filters. `Events` returns to the list.

`Add to` chooses a session or `No session` for manual entries until the DM leaves Timeline.
When the choice differs, show `Until you leave Timeline` and `Use playing session`
or the name of the suggested session. The link resets the destination and stays on Timeline.
Keep Notes, combat and recording in the same session.
With no sessions, show `No sessions yet` and `New session…`. Hide the session filter.
Ctrl+N focuses Day and waits for the DM to choose a kind. On an empty Timeline put one
primary **Day 1** button and a quiet **Other events** menu under the introduction. Put the
destination below both. With events in the list, use the Kind order and a plus sign for
each Add button. Keep Day and Long rest visible in tight spaces. Use the remaining room for
Travel, Short rest and then the other kinds. `More actions for adding events` holds only the
ones that do not fit. Use `Record fight` on buttons and menus. Explain in both places that
the session plan is where to plan a fight. Keep a linked fight's kind fixed. Offer
`Add long rest` under Linked fight. Name the rest’s session below it. For a continued
fight use `Add to` and for a single session keep the fight’s own session.

Match the whole day number in a date search such as `Day 1`. Show the matching passage
for a hit in Notes or a saved encounter check at every width. Opening the row
reveals the passage without taking the keyboard from the list. Include `Unassigned` in the session filter.
Start the list keys at the open event in view or the first
visible row. Keep the open event visible through edits until the selection or filters change.
After a filter change prefer the open row, then the nearest neighbour of the top row.
Keep each filter that matches a new or linked event. Keep the original `Restore filters` choice through subsequent reveals until the DM restores or edits the filters.
When no events match, offer **Show all events** to clear the search and filters.
Use Alt+Up and Alt+Down or the row menu to move one place. Stop before a hidden neighbour
and offer `Show all events`. `Place after` can move farther.
After `Delete event` keep the nearest row active. Undo reopens the event if it was open.

Keep the event kind or day number, save state and menu above the scrolling form.
Include the title in that heading only while the Title field is partly or fully out of view.
Show `Close details` beside the menu only when the list is visible. Escape first leaves a
field, then closes the event. The `Copy link` menu item shows the link text. Confirm copying
for two seconds in the save state, or on the row for a closed event. Show one receipt
for the event and Timeline file that supplied the link. Keep fight links live.
Both menus and confirmations say `Splat only` for a Day.
Start the form with Title. Enter returns to the list. Pair Kind and How long, with the
duration examples under How long. A day has just Kind with its start time as help.
Show the long rest ruling before Notes. An unassigned rest cannot change starting HP.

Show the first suggestion as a Use button beside the Where caption. A suggestion is one text edit across a save.
Stack Session and Place after below `READER_MEASURE`. Keep `Open this session` under Session. For a fight
played in several sessions, `Started in` identifies the assignment. Add a `Continued in`
link to each later session. Use `Dropdown` for Kind and `Picker` for the session and event
choices from `TimelinePage::follow_choices`. Show a refused move under Place after.
Title, Where and How long share a field builder with the plan. The file, event id and
field identify the input. Notes shares its typing history and linked note results with
the plan. Show at least three lines and use the measured space left by the form for a longer note.
On short windows put Notes after the rest ruling and before Where, Session and Place after.
Show `Other fields in Timeline.md` after the notes that mention the event. Loading
different words starts a new history. Keep a closed editor only while it has a result.
Leave new plan titles empty. A title that is empty or only says the event's kind is no title
(`Event::own_title`): the header, the row and the label say the kind once (`Day 1`, not `Day 1: Day`). The
file and the event links keep the title exactly (`timeline::Stored`): `## Day 1: Day` stays in `Timeline.md`. Context shows visible
out of total while filtering; the filter says Major events.

Keep the open event's results, including notes, session, kind, move, starting HP and link
updates, in its detail footer. Ctrl+Z uses the focused pane, with a field's own history first.
Show the result of moving another event in the list footer. Keep earlier additions available
under Older results. When the latest Add ends, an older
one stays folded. The list footer follows short lists and stays at the bottom of long ones.
Put deletion and file notices there. The one-column form also shows these notices.
Show an unreadable file above the Add strip with `Try again`. A missing duplicate link
immediately refreshes the comparison notice and names the missing file.

On Travel, show `Encounter checks` whenever tables are available. Start at `No checks`.
A table menu has its arrow after the name on both pages. Distinguish identical names by
file and identical names in one file by key. Explain a blocked roll below the table.
Use `Use roll` and Enter for a typed result. Roll only empty rows in a batch.
Keep invalid manual rolls selected until corrected. A successful roll clears the field
and reveals its result and actions. Keep the result and Undo in the checks block.
Use `Table for new rolls` and explain that earlier rolls stay. Leave `XS` between days and
put the result and Undo after the rows. Offer `Jump to encounter checks` only when the
selected table is outside the visible form. Show `Unsaved` while a journey
duration waits for Enter or blur.
For a conflict, show the comparison until the DM chooses what to keep. Removing an event counts notes that still link
to it and uses warning tone when any do. Show `Saving…` during the delay and `Saved` when unchanged.
When saving is blocked, show `Unsaved` for an edited event or `Saving blocked` for an unchanged one.
Keep the short cause in the header and the full message with `Try to save again` in the footer.
If Splat wrote the file but could not confirm the save, say `Save not confirmed`.
For Travel without a table, explain how to use `Add to roll tables` in World.
If a roll links to an encounter or group, offer `Assign session` on an unassigned journey
so the DM can plan it without rolling again.
Rests show the current kind’s default duration as a faint placeholder, with Starts and Ends below duration help.
The clock counts a number and a unit (`4 hours`, `1 day`,
`half a day`); the help names these forms. A length it cannot count is a warning, not a muted fact: the row's
detail and the plan row say `⚠ Not counted in the day’s time` in the warning colour, with how to write it on
hover, and in the open form the same warning takes the place of Ends, so the fields below keep their place. Rename never changes notes automatically. The offer is the Library's, from one function:
`Change links from “<old>” to “<new>”.` with `Update N links`, in the event footer; it updates old-title aliases as one batch with Undo,
and checks every note first: if one is changed on disk or needs a choice, no note is written. Each note is then
saved on its own, after one more check of its file. If a save fails part way, nothing is rolled back: one result
names every note already written and the error, and `Undo link update` puts back exactly those; the result stays
until Undo or a new update. Undo writes only into the file the update wrote, with the same bytes and session ID.
If Undo fails on any note, the result names the first such note, gives the reason and the next step, and keeps
Undo for the remaining notes. Custom aliases remain.
Keep the result and Undo through navigation and unrelated edits. Verify the affected notes at
Undo. Never read files during a redraw to decide whether to show Undo. A new update or a campaign
change ends the result. Completed link updates use the success tone.

A Travel event's checks are lines of the event: `- Checks table: road` (no key while none is chosen) and
`- Check at 24h: "16 · …"`, one for each result, its words in quotes so that the reader of the format before
them keeps each as one string. A check's identity is its offset in hours, never a day's name. A fight begun from a
plan line with that mark carries `journey=<event> at=<hours>` in its `%% splat … %%` line: it follows the
journey, and the clock starts it at the check while the journey still covers it (W5-D1). Its planned row ends
its second line with `· Day 2 · <journey>`; the journey's name goes, then the day, so the row keeps its lines. Its
Timeline row, once played, ends its second line with the same words (`Fight · Round 1 · Session 1 · Day 2 ·
Travel`), read again only when the Timeline changes. The mark is one whole
comment; the words before and after it are the line's own. The clock places the fight while it is a fight and its
journey covers the check (`checks::covers`), and the clock after the journey is the later of the journey's end and
each such fight's end. A road fight's removal takes the line break its insertion wrote, so its Undo gives back the
file to the byte; every other removal is as before.

Version 2 stores event lists and day IDs in comments below headings. Every write renumbers days to the
displayed clock. File items use Fight and Major event; accept Encounter and Event in any case, with or without
a colon. Preserve outside prose, unknown properties and event fields. Keep the original Markdown of
an event for Undo. Restore it only if the event still has the words and formatting the action left.
Separate app and outside event edits
save together with an info message in the list column, as other results there; same-event edits need a choice. Compare at the first difference, with
`Copy my draft` and reversible `Use disk version` first. Confirm `Overwrite with my draft…` separately
and explain that it cannot be undone. Bind confirmation to the two versions shown.
If either changes, show the new comparison and wait for a new press. Offer replacement
only when Splat can compare both versions. Read and check the file before replacing the draft.
`Undo reload Timeline.md` restores the draft against its original version and keeps unrelated outside edits.
Where the two edits conflict, show the choice again. A new edit or a change to the loaded file ends this Undo.
Flags name their line (`Line 9: …`) and are warnings in the
footer of each pane that shows the events (the Timeline list, a session's plan); the typed file line under the last
flag holds `Timeline.md` with `Edit in Obsidian` and `Show file`, and a second timeline file is a warning with its
own file line; a flagged day keeps its Day icon and adds a muted `Small` word after the heading with a warning icon (`⚠ Written as Day 5`). Rail conflicts use warning Timeline changed on disk; write failures
use error Timeline not saved. Run updates change only the Result line and never convert Timeline.
Undo of Start round 1 removes an untouched automatic event. For an edited event it clears
the result and keeps the title, other edits and block ID. Redo updates the same event.
The plan and the Timeline count a fight once in each session where it was played. Opening a fight
to read it leaves those sessions unchanged. **Move it here** moves the whole fight to one session.
Bind the offer to the original fight and destination. Undo restores only its previous sessions.
A note edit, a change to the fight or a change to the order, timing or session membership ends
the offer. A change to another event’s words leaves it available.

Copied sessions say `<first file> and <second file> claim to be the same session.` They offer
Make <file> a separate session with `Undo separate session`. The header names the clock (`Now: Day 1, 00:10`) only once a day sets it. Moved or deleted note drafts
offer the new path, a new file and red `Discard`. Discard follows the moved file when it still holds the note:
the editor shows that file's words and saves there. With no file left, the editor keeps the last saved words in
the File gone state, says so, and offers `Save these words as a new file`; no edit or Save writes the old path.
A new file takes a new identity only once it exists: if a file arrived at that path, nothing is written, the draft
keeps its identity and the File gone state, and the warning says why above the choices. Discarded or reloaded
words stay recoverable when the draft follows a later outside edit; their Undo then meets the conflict choice. When Splat found the note under a new name, the warning
says so: `The note of <session> was moved or renamed. It is now <file>. Your draft is still here.`; `gone from the folder`
is only for a note with no new place; Discard says `Draft discarded.` with `Undo discard of <note>`. After
`Use disk version`, a note says `Reloaded from disk.` with `Undo reload <note>`, as World does; each Undo
names the note (or template) whose draft it brings back, as its warnings name it. Missing folders offer `Edit session folder` or `Edit run folder`.

A session notice that arrives on its own normally sits in the bottom banner. Include processing
results (`“<session>” is processed. …`, with the close icon named `Dismiss`), a copy that claims the
session, notes whose properties cannot be read, and warnings about a note or template draft.
Keep the note’s warning and choices in the banner throughout the
[session note comparison](#keeping-a-draft). Put **Compare changes** below the draft.
Show the two versions only on request. Keep each cause and its tone. Name the note in the warning,
such as `The note of <session> changed on disk. …`, `… is gone from
the folder. …`, `… was moved or renamed. …`, `… was not saved. <reason>` (an error). A template’s warning names the template. When both need a decision, show choices for the
visible editor and keep a rail link to each. In the banner they follow the recording alerts, whose order and one primary stay as they are, and each
wraps at `LIST_MEASURE`. A recording alert is a typed fault with its choices and its close icon; it holds at most
one primary (`Choose an input` when no input is chosen, else `Continue processing`, else `Record again`), and only the
alert the banner gives its primary shows it filled. A blocked `Continue processing` says why under the alert, as every
locked choice does. A plain recorder error keeps what the recorder itself said on hover over the alert's words
(`FaultMessage::hover`). `“<session>” is processed.` is a result said where it happened (`BodyMessage::result`), in
the success tone, with its close icon and no way back. The result of the DM's own action on the page, and the notices about this page, sit in
the session pane's message footer (`design::Footer`), below the pane's body, so the title line, Last time,
the plan's rows and the recording row never move when one comes. The page footer spans
the left panel and draft. **Plan** keeps its own results below the plan rows.
`Recording saved` belongs to its file and session. Offer `Show recordings` to open that row.
Showing the list, starting another recording in that session, losing the file, changing campaigns
or choosing Dismiss ends the message. The footer also shows recording deletion results,
`Added to the notes.`, `<file> is now a separate session.`, where an open run stays or moved, `No entry
is named …`, `Draft discarded.` or `Reloaded from disk.` with their Undo, the warning that this is not the session
being played or that its date has passed (a warning wherever it shows: this footer, the Notes panel's footer, the
Record step and the rail's `Old session`; R41). A live recording keeps its status in the header. Another
session's recording state (`● Recording 12:04 in Session 1: …`) is in the bottom banner, so it moves nothing on the
page; while the banner says that recording stopped saving audio, it does not say it again. (It stays out of the
typed footer until a footer notice can colour a state word.) The plan has its own message
footer below its rows for its Add, Remove, ruling and deleted-run results with their Undo, the file's notices, the
group being assembled elsewhere and a rename problem, and each fight's `Add rewards` result and fault, naming the
fight; no result sits under a row. The row keeps its own state word (`✓ In notes`). The marker `Add` result
(`Added “<event>” to <session>.` with `Undo add <event>`) is in the session pane's footer; the marker row keeps `✓ On the
timeline`. The Notes panel beside a run and the Templates editor have one footer each for their draft's result,
the panel's date warning, the template action's error and the delete result. When the
banner makes the note's view shorter and the view was at the note's end, it stays at the end, so the line being
typed stays in view. The banner is at most a third of the window; longer content scrolls inside it, with the
recording alerts at its top, and a choice that gains keyboard focus comes whole into view (`ScrollColumn::follows_focus`).

### Notes panel

Ctrl+J opens the current session’s note. On Session, the Notes hint names that session and gives Alt+Left for a return to a different draft. Escape keeps an open form before a jump. Elsewhere it
toggles the Notes panel, with the same title, date and save words. The panel shows the note
from `## What happened` onwards. The editor fills the space between the panel’s gutters at every
splitter position. **Source** and Ctrl+E switch all blocks in that window.
**Sections** gives the whole note’s word count and headings. Choosing an earlier heading
brings it into the panel and puts the caret there. Return to the previous draft on Session unless
the DM chose another note, the old one is gone, or the current one needs a decision.

Place the caret on a fresh line at the end of that section, or at the end of the note if
the heading is missing. Reuse existing line breaks. Keep any missing breaks in this view
(`FreshLine`) until the first insertion. Show the space for the new paragraph before typing.
Save the breaks with that text in one Undo step. Opening
and leaving the line alone changes neither the file nor the draft's history.

Words typed or pasted while the keyboard is with the page (a press on blank page
room, no control holding it) go into the panel's note; while that is so, the panel's editor shows the focus
ring (`NoteEditor::typed_here`), so the DM sees where the words go. The editor holds the whole note and keeps
its caret in bytes of the whole note; the window only says where the shown part starts. Nothing stores or moves the window. Each time the words or the
caret change, it is read again from them:

- The part starts at the first heading of any level whose words are `What happened`: its text as the Reader
  shows it (`Heading::words`, collected once from the parse's own events inside the heading; names compare as
  `HeadingKey`s, made only by `HeadingKey::of`). Marks and blanks around the text do not count, inline marks are no
  words, a run of blanks (a no-break space too) is one space, and case does not count, as Obsidian resolves a
  heading link: `## What happened `, `### what happened`, `## **What happened**` and `## WHAT HAPPENED` match
  and `## What happened later` does not. A Reader jump to a heading names it by this rule, with the marks a link
  cannot hold also taken out (`LinkHeading`). With no such heading, the part is the whole note. A heading is one as the Reader parses it: a block of
  the note itself, so a `#` line in a code block, a quote, a list item or an HTML block is not one, and a
  setext heading (`What happened` over `---`) is. Its section ends at the next such heading of its level or
  higher. One function (`sessions::section`, on `sessions::headings`) gives a section's heading and its words
  together, for every feature that finds a section by its heading: the panel, the fresh line, the recap,
  carry-over and its embed, the plan's lines and inserts, the plan summary and `Add rewards`. A feature
  takes both ranges from that one call and does not search the words again. Every reader of a session note's
  lines (the plan, the recap's fallback, carry-over, embedded previews) takes them from the same parse
  (`Headings::blocks`): a line in a code block is never a heading, a task, a link or an embed, and carry-over
  copies a code block whole. The plan's links come once from those blocks, each with its place in the note
  (`PlanLink`); the plan's rows, Remove from plan, road days, the fights still to come and carry-over all
  take that one list. A link in a heading inside the plan is a row. A draft reads its headings once per change
  of its words (`NoteBody::headings`), and every reader that a frame reaches keeps its answer for the words, so
  a frame where nothing changed reads no headings and walks no blocks.
- The window starts at the part, or at the caret's block when that is higher. So the caret is never outside
  the window, and a change of the window never moves the caret.
- While the DM types in the heading and it stops matching, the panel shows the whole note, and the letters
  stay together. With a second matching heading, the panel keeps showing from the caret's heading.
- A write on the page, an act's write, Undo and a load all change only the words; the window follows them.
  A closed panel needs nothing: when it opens, it reads the words as they are.
- A view that takes the words whole (other words loaded from the file, or a view too far behind the note's
  changes) carries no selection onto them: its caret is the old caret's byte, clipped into the new words. In the
  panel, a byte above the part's words (above the part, or on its heading's line) goes to the start of the first
  line under the heading, or the note's end when the heading is its last line, so the next letter never goes
  into the heading. The same words change nothing.
- Undo puts back the selection it states in each view of the note. When that selection is above the part,
  the panel shows from its block.

The Reader parses the whole note and draws it from the window on. A link in the panel
can use a reference defined above the window in either mode. Up on the first row and Left
at the first byte stay there. Ctrl+Home and Ctrl+A start at the window's first byte. The panel's editor
(`Messages::pane_editor`) grows with the text up to the space above the panel's footer.
Then the text scrolls inside it.

Keep one Undo owner for each write to the note (`NoteBody`).

- Ctrl+Z on the page and in the panel uses the same draft history. It covers typing,
  a recording's summary, a plan line from the picker, a scene's tick and a renamed group link.
- An action with its own result and Undo ends the text history. Only its own Undo takes back
  rewards, an event's link update, a removed scene, fight or group, or a carried-over line.
- Loading, reloading or discarding ends the text history. Ctrl+Z in the editor cannot remove
  changes from disk. The result of Reload or Discard has its own Undo for the draft.

Opening an older note closes the panel. Lookup replaces Notes, which returns when
Lookup closes. A run-side task such as Conditions replaces Notes when both cannot fit.
Escape closes a popup first. Give the note editor one Escape to end the local edit.
A second Escape closes the panel. Tab indents inside the note and cannot reach Next turn.

Run buttons keep working and return focus to notes after each step, except a field being typed in. Clicking a
row or Amount takes focus to Amount for one number. Letters there go to notes with preceding digits. Typing
and pasting with nothing focused still go to notes. Nothing focused is the same on every page: the shell's page
area holds the keyboard (a press on the page's or the rail's blank room, Escape out of a field, a closed menu or
panel), and no page has a focusable element of its own around its content, so a press on blank page room never
takes the DM's next words away from the note. Typed keys, a paste and an input method's composition there all
go into the note's editor, which then holds the keyboard. During a conflict they go to the local draft.
With no open draft, never send them to a note made later. Mark automatically written words as a draft, make second-pass changes
readable, and offer Add for transcript markers rather than placing them automatically.


## The DM screen

The DM screen shows **tiles** on a **grid**. Play starts with **Play session**, **Start round 1**,
resuming a live fight or starting a recording. Without play, show
`No session is being played`. If the current session has a note,
show its name and date and offer `Play session` without changing the date. Otherwise explain when
a session plays. Offer the named session first, then a paused fight or a new session.
Say where a resumed fight will record events, including when there is no session.
Keep the last session and its Resume and Dismiss controls together at the same edge.

**View grid** opens the campaign readers and Lookup before play. Session tiles and
live actions wait for play. **Session choices** returns to the start and resume controls.

Use one place above the grid for the offer to resume a session and the active play controls.
After `Dismiss`, put the DM screen heading in the same space. Keep its height even when the
offer needed a second line to explain why the session could not resume.

Here and in the play bar, `Resume fight · <name>` opens a single paused fight.
With several, `Paused fights (N)` opens the choice in Encounters. Use the same checks as resuming
from a plan so a refusal or a fight that has ended is visible.

Arrange works without a session. It shows each tile's available content. `Arrange`
waits, with its reason under the controls in muted `Small`, while
`DM screen.json` cannot be read (`Fix DM screen.json to arrange tiles.`); then the file's fault follows, the
same message as the page's fault view. A press on `New session…` goes to the new-session form; one that is
open already is shown as it is.

The rail starts with `DM screen` above `Encounters`. `Play session` on the Session page opens the DM screen.
Combat and recording can start play without opening the DM screen.

It is a ledger's spread, not a dashboard. A tile has no card, no fill and no radius in play: a `Label` title
over a hairline, as a ledger column has its head, and its content on the page surface. Room and hairlines
separate tiles.

### Grids

- A grid has 12 columns that share the page's room, with `L` between tiles, from the page's text edge to `L`
  before its scroll bar's lane, so the last column is as clear of the lane as of another column. Its
  rows share one **row height** from 48 to 120 px in steps of 4. In Arrange, use a stepper
  named `Row height` with `px` after it. Give each tile a column, row and span of whole
  cells (`screen::Place`). No two tiles of a grid share a cell.
- A tile is as tall as its rows and the gaps between them, and it never grows with its content: beyond its
  room its body scrolls inside it. For a short single row, reduce the gap below the title and
  borrow only enough of the gap below the tile for one whole `Read` control in Play or the resize
  handle in Arrange. Leave the saved spans and neighbouring tiles in place.
- **Compact grid.** Share the available width down to 720 px. At this width two columns
  give a small tile 106 px. Below it, keep all 12 columns in place and let the grid scroll in
  both directions. Reserve separate lanes for its scrollbars. Keep the play bar, warnings
  and grid controls outside the scroll area. Arrange can use two rows for the controls.
  Keep Notes or Lookup docked beside the grid. A wide tile wraps its text to fit the
  viewport. Its reading area follows the part of the tile in view. In Arrange, its frame
  and resize handle stay on the grid.
- Each grid keeps its own horizontal and vertical position. Reveal a tile when it gains
  keyboard focus, after adding it or after a keyboard move or resize. Bring a focused
  control into view on both axes. Opening a panel keeps the active tile in view. Closing
  the panel restores the earlier position unless the DM moved on.
- In Play, a fresh scroll moves the innermost column with room in that direction. A scroll
  over a title, an empty tile or the end of its content moves the grid. A swipe already
  in progress stays in its starting view. Alt+wheel pans over any tile. Alt+Shift+wheel
  pans sideways. Alt+Up and Alt+Down pan vertically. Alt+PageUp and Alt+PageDown
  pan left and right. Outside text fields Shift+PageUp and Shift+PageDown also work. Show
  the exact sideways gesture, key pair and direction even when the panel leaves a narrow
  grid. When a side panel opens, keep the focused tile visible. Keep the start of adjacent
  Quick actions and Due rows visible if the tile’s minimum width remains. In Arrange
  a plain wheel moves the grid.
- An empty grid says `This grid has no tiles. Choose Arrange to add one.` and keeps `Arrange` in the band.
- Keep a chosen row height on this computer. Otherwise fit the seven starter rows to the
  window while the tile positions and spans match the starter, including after saving tabs.
  Choose `Automatic` to restore this for all campaigns on this computer.
  Empty grids use the starter height. For other layouts start at 72 px. Grow the rows when the window can fit the grid
  through its last occupied row, allowing for at least 12 rows. Use the same height for
  the grid, its preview, the stepper and drag targets. Resizing keeps the selected grid.
- **Several grids.** The DM screen holds one or more named grids and shows one. The band at the page's
  bottom edge (one `Read` row under a hairline, drawn outside the grid's scroll so it never scrolls) has,
  a name for each grid while the names fit. Otherwise the current name opens a menu with the
  current grid checked. If names repeat, number the grids in shortcut order (`2 · Table`) in the
  band, previews and pin destinations. Rename still opens with the saved name.
  At the right is `Arrange`. A press on a name shows that grid. Only one **preview** opens
  above the names. It follows the pointer or the name that holds keyboard focus.
  The raised layer shows the grid's name in `Strong` and a hairline box for each tile in the Play layout.
  Scale the rows, columns and gaps together. Start at 192 px wide and enlarge the whole outline if
  a short tile needs more room for its title. Keep the outline inside the layer's available space.
  Show titles in `Small`, cut with `…` in a narrow box. Omit the title when a whole line cannot fit.
  The preview draws no tile content. The focused name has a ring on its whole target.
- Ctrl+PageDown and Ctrl+PageUp show the next and the previous grid, and stop at the ends. Ctrl+1 to Ctrl+9
  show grid N. The grid shown, and the tab shown in each tile, are kept for the window and the
  campaign (UI state), not in the campaign's file.
- A change of grid moves nothing in a tile: each tile keeps its scroll place, its caret and its results while
  the page is shown.

### Play and Arrange

One enum holds the page's mode (`screen::Mode`), and one function makes each move between its states.
Every act on `DM screen.json` holds its target first (a tile, a grid, or the whole screen, as it is in the
file) and is written by one commit, which checks that the target is still as held, as the file said it (a
hand edit that the lenient load repairs to the same place is still a change); so an act never writes over
a change it did not see.

- **Play.** Tiles act. Pin a reference in a new tab or in free space, or add a Current
  section tile from the band. Each layout change gives Undo. An empty tile offers
  `Remove empty tile` in Play. Use Arrange to move, resize, split or remove a populated tile.
  A tile responds only while the page plays its grid. One gate around each tile drawn in
  Play (`tile::gate`) stops a press or
  a key when the page does not play the tile's grid at that event, so a control the last frame painted
  before Arrange began, before another grid showed or before another page showed does nothing, whoever
  made its handler (a view the tile hosts, such as Lookup's Trackers, too). A field's typed words and its
  blur do not pass a gate: a kind's handler comes from the tile contract (`tile::on`), which checks the
  same rule. Hiding a tile closes its amount field. Keep a changed amount inactive
  for that action, tab, session and campaign. Resume reopens it without submitting it.
  Escape in the field cancels the command. Removing the tab drops the command.
- **Arrange.** `Arrange` in the band (or in the empty state, with no session played) turns it on, and `Done` (primary, Enter, Escape) ends it; Enter is
  `Done` while the keyboard is on a tile itself or on no control (a focused `Remove` or the row height's
  field takes its own Enter). Show the active tab's content in place. The DM can see the party,
  fight, notes, entries, Lookup results and tracker values while arranging tiles. Show the words
  of quick actions. Leave out live controls, links and editors. Drag the body to move the tile.
  The preview leaves the Play view's selection and scroll position alone. Reading the live
  session in Arrange also keeps the note open in Prep and that note's Undo.
  Each tile has a hairline frame with `RADIUS_CONTROL`, drawn `XS` outside the tile's text edge, so the
  title keeps its place in both modes. Keep Add tab, Tile actions, the settings gear and
  the trash icon for Remove tile at the end. Put the gear's action in Tile actions on a small tile.
  If the tile is too small for another tab, put Add tab in Tile actions with the
  minimum size it needs. Keep the title readable.
  Show numbers 1 to 9 in reading order where they fit, with at least `XS` before the title.
  Always show Arrange guidance above the grid. Keep the height of the play bar when it
  wraps. If Lookup or Trackers needs the grid's Lookup tile, offer to
  finish Arrange and open that view. Done alone never opens it.
  Mark the right edge and show free cells as one faint dot at each crossing of a column
  gap and a row gap (at the gap's centre), none under a tile, for the rows in use and two more or for the
  rows that fill the room, whichever is more; only the rows in view are painted.
  When Arrange ends, a tile's settings or `Rename` closes.
  Keep unfinished changes locally for the next time the DM opens that form on the same grid or tile.
  While `DM screen.json` cannot be read, Arrange waits (`Mode::Waiting`): the page shows the file's fault,
  and the form open is kept with its words, not drawn, and nothing writes it; when the file reads again
  on the same grid, Arrange comes back with the form as it was (its refusal that the file could not be
  read goes); on another grid, Arrange comes back with no form. A drag keeps the viewport width,
  column width, row height and gap that made its cells. If a measure changes before the next
  drag event, drop the drag without writing. A panel can open or close without ending Arrange.
  - **Move.** A drag on a tile moves it. An outline at whole cells follows the pointer, drawn as the tile's
    frame is and holding the tile's title in `Label` at its text edge: in the accent colour where the tile
    can go, and in the warning colour where another tile is, with `Taken by “Party”` under the title in
    plain warning-colour `Small` (`Taken` when more than one tile is in the way). The tile being dragged is
    faded until the drag ends. Dragging near the viewport edge pans the grid.
    When one other tile overlaps and each fits the other's place, show the swap and
    swap on release. Otherwise a release over taken cells puts the tile back.
    Escape drops a drag with no write, as does a change of the grid
    shown, a change of the tile from outside, a change of viewport width, or a file that cannot be read.
    Arrange shows the grid whether a session is played or not (`Mode::holds_grid`), so a session that
    stops does not end it.
  - **Resize.** A 24 px handle at the tile's bottom right corner changes its spans; its grip is drawn
    12 px, muted, and in the text colour on hover. It stops at the tile kind's least span, at column 12, and
    at another tile: the outline (with the title, as for a move) shows the span the tile reaches, the tile is
    faded, and a release writes that span. If another tile moves during the resize,
    update the outline and the saved span from the pointer's last cell.
  - **Keys.** With a tile focused, the arrows move it by one cell, Shift with an arrow changes its span, and
    Delete removes it. Give a pressed, dragged or added tile the keyboard. Name an obstacle
    or the minimum span when a key cannot move or resize a tile. Show Ctrl+Z on the newest
    layout Undo even with an Arrange menu open. The key closes that menu and takes back
    the change. Text fields keep their own Undo. A dialog blocks Undo on the grid.
  - **Add.** `Add tile` in the band is a menu of the tile kinds, at least as wide as its button. Each kind
    has one muted line under its name that says what it shows, from the kind's own row (`Spec::about`).
    `Add tab` shows the same lines. For Entry, choose a search result by name, type and
    source. For Section, choose a heading. For a new Quick actions tile, choose actions
    before Save. Saving with none selected creates an empty tile. Cancel and Escape leave the grid as it was.
    Every new tile takes the first free place of its default span in reading order and
    comes into view with the keyboard. `Add tab` puts the choice in the original tile.
  - **Grids.** In Arrange, show grid names as tabs while they fit in the band. Otherwise use
    Play's menu with the current grid checked. Keep Ctrl+Tab in the band. Follow with `Add grid`
    and a `⋯` for the shown grid (a square `Read` icon button named `More actions for grid “<name>”`) with `Rename…` (a
    small dialog) and `Remove grid`. A new grid is named
    `Grid N`. Show it empty and open Rename at once. Offer `Keep Grid N` and `Rename`.
    F2 opens Rename for the current grid. Cancel there leaves the grid alone.
    Two grids may have one name. Each tab is its grid's. A blank name is
    refused, and the dialog stays open with `Give it a name.` At the band's right end are `Add tile`, `Row
    height` (its name in muted `Small` before the stepper and `px` after it: − and + move by 4, and a typed
    height is taken whole, to the nearest step, on Enter or when the field loses the keyboard) and `Done`.
    Escape in Row height drops the edit and keeps Arrange open.
    The last grid cannot be removed (`A DM screen has at least one grid.`).
- **Undo.** The last change to each tile has its own `Undo` in the shared footer. A pin or a
  tab change belongs to its tile. A swap or split belongs to both tiles and ends when either
  changes again. A grid rename keeps the tiles' results. Removing a grid ends them. A new
  grid keeps its `Undo add` until the first change to that grid. Open the older results to
  reach changes before the newest. When two changes have the same name, give each
  tile's grid, column and row. Reserve two lines for the newest result and the fold.
  Open older results over the grid in a scrolling list. Keep the grid in place.
  Undo checks the latest saved bytes of `DM screen.json` and restores just the affected
  objects, keeping unrelated changes. Undoing all independent changes restores the exact
  original file, or removes the file if the first change created it. If another tile now
  occupies the space or holds Lookup, the footer says why and keeps Undo for another try.
  A failed write also keeps Undo and gives the system's reason. A change from outside ends
  all layout results. If Undo finds that change, it says `Nothing was put back. DM screen.json
  changed since.` A switch to another campaign or closing Splat ends every layout result.
- **Answers.** The shared footer shows results and refused writes from the DM screen file, tile actions,
  and Lookup views drawn on this page. Each kept result keeps its owner's Undo ticket, and the footer
  shows a ticket once. The grid scrolls above it. A dialog shows its own refusal and stays open.
- Arranging needs the mouse only for a drag; every act also has the keys above or a control that Tab reaches.

### The file

- Version 2 of `DM screen.json` in the campaign's root stores the grids, tile positions, and
  tabs in order. Each tab has a stable ID, a kind and its settings. Splat converts version 1 on
  campaign open with a checked write. If version 1 arrives while the campaign is open, the
  next successful write advances it.
- Without a file, start with one grid, `Table`, with a party tile, a Current section tile,
  the Lookup tile, an encounter tile, and a tile with `What happened` and `Rolls` tabs.
  Lookup fills the right column. Fights and groups sits below Party on the left, and
  What happened below Current section in the middle. Save this grid only on the first layout change or pin.
  Keep the starter grid's sizing rule through the first local write and subsequent changes
  in this visit. Apply the [saved grid rule](#grids) when loading a saved layout.
- Splat writes the whole file after each arrange act and each change of pins, through the shared whole-file
  write, and only while the file still holds the bytes Splat read. When it holds other bytes, Splat keeps
  them, shows what they hold, and says `DM screen.json changed outside Splat. Your last change was not
  saved.` A change of the file from outside is read when it lands, in either mode.
- A file that does not parse stops only the DM screen: the page says what is wrong and where in plain
  words (`Splat cannot read line 3 of DM screen.json.`, or `Splat cannot read DM screen.json.` when the
  parser gives no line), then the parser's words in muted `Small` (`outcome::fault_words`: `DM screen.json ·
  line 3: …`), then the next step, `Fix the line in an editor. Splat reads the file again when it
  changes.` (`Splat reads the file again when it changes.` with no line), with `Open the folder`. The rest of the campaign works. Splat never replaces a file
  it could not read. Offer **Use the built-in screen for now**. Keep the saved layout
  untouched. Keep the fault and `Open the folder` visible. Disable `Arrange` with the
  reason `Fix DM screen.json to arrange tiles.` until the file reads again.
- Every level keeps the fields this Splat does not know (a newer Splat on another computer wrote them): the
  file's, a grid's and a tile's, each with its value, through every write. Splat keeps a field it does not
  know with its value; a number beyond 64 bits is not kept exactly. A tile whose kind this Splat does
  not know is kept whole; only its id and place are written anew (a repair, a move), and it shows `This tile
  needs a newer Splat.` in its place. Splat can change key order and whitespace. It writes the file
  whole, two spaces deep, one line for each tile. A place outside the 12 columns is brought inside them, and a
  tile that shares a cell with an earlier one moves down to the first free rows; neither is written until the
  DM's next act.
- A sync conflict's copy under another name is not read.

### The tile

- **Title line.** One `Read` row: the title in `Label` at the tile's text edge (a kind's name in capitals, the
  DM's words as they wrote them: `screen::Title`), then the tile's actions as `Read` icon
  buttons, then its status. Put each tab's own controls before the tab menu and Add tab so those
  two controls keep their place when the tab changes. Keep the whole line clear of the scroll bar's
  lane. A hairline lies under it. The title shortens with `…` and keeps its whole words in
  hover and its accessible name.
- **Focus.** The tile that holds the keyboard has its title in the text colour and a 2 px accent rule under the
  title line in place of the hairline; the others have a muted title. Nothing changes size.
- **Prose in a tile.** Current section, Section and pinned entries share `kit::TileProse`.
  Use `TileProse::new` for a read-only section, `TileProse::editor` for the Section editor and
  `reader::entry::pinned` for a pin. The design lint rejects direct use of general readers,
  editors and prose type in DM screen code. The host sets the appearance. The content decides
  which links, rolls and editing actions are available.
  - Use `Prose` at every width. Consecutive list items have no extra gap, even when one has a link.
    A reader starts at the tile’s own inset and leaves `S` between paragraphs. Stop widening
    ordinary prose at `LIST_MEASURE` in the editor, read-only views, previews and
    embedded notes. Let tables use the full width.
    Ctrl+F searches the active reader or editor. Page Up, Page Down, Home and End move
    the active reader. Press below the last editable line to write at its end.
    Its section headings have `XL` above unless first, and `XS` below. An editor keeps source lines.
  - The title rule is the only heading rule. A thematic break keeps its line. Tables run to the
    text width, clear of the scroll lane. Stat fields, skill rows and roll controls keep their own type.
- **Body.** A tile is a `Pane`: its body scrolls inside the tile beside the scroll bar's lane.
  Its kept results and write refusals show in the shared page footer.
  While the body can scroll further down, a hairline lies at its foot; once the content ends there, none
  (a footer has its hairline always). The contract draws it for a body and for rows; a kind whose content
  scrolls inside itself (Lookup, its found note and Trackers in it, the entry tile's Reader) draws it with
  the same part (`kit::scroll::foot_rule`, through `kit::Pane::scroll_ruled` or `kit::scroll::ruled_column`).
- **A wrong reference stops only its tile.** A note that is gone, a heading that is gone, an entry that no
  package gives, a quick action that is no longer in play: that tile says what is missing by name, at the
  empty state's place. Give the next step as a link when the tile can take it
  (`Change section…` for a missing note). Every other tile works. Its words start at the text edge, as
  every other state's do. The warning icon ends the title line after the tile's actions, where
  the Party tile's source status stands. Its accessible name and tooltip repeat those words. An icon hung in the margin would lie on the rail's splitter or the next tile's scroll lane.
  The contract draws the warning mark, apart from the body: from `Body::Missing`'s words, or from the
  view's `warning` when the body still shows (a heading that is gone keeps `Add the heading`; a quick
  action not in play keeps its slot, `(not in play)`; an entry tab no package gives offers `Replace entry`, its
  words through `tile::missing_words`). A footer's `kit::Message` keeps its bar and icon before its
  words.
- **Keys.** F6 and Shift+F6 are the app's pane step (`kit::pane_step`): each tile is a pane, in reading order,
  then the page's band, among the window's other panes (the run strip above). A tile's box takes the
  keyboard (`pane_step::takes_keyboard`) when the tile has no control F6 left there.
  Hold Alt in Play to show the first nine tile numbers before their titles in muted `Small`.
  Alt+1 to Alt+9 go to tile N. The page's keys work wherever the keyboard is while the page is shown (a rail
  item just pressed, Lookup beside it), but a character typed while a field has the keyboard is the field's
  (`kit::field::typing`). In a tile, Tab reaches each control. The keys below act while their tile has
  the keyboard. Three `kit::key_table` tables hold the page's keys (`keys::KEYS`, `TILE_KEYS`, `ARRANGE_KEYS`): the
  page dispatches each key by its row, and the app's Keys panel (F1, `Keys` in the rail) shows the same rows
  under `On the DM screen`, `In a tile` and `In Arrange`. A row a tile dispatches (`Chord::Part`) is in the
  table for the list. Ctrl+1 to Ctrl+9 show grid N here; on the Run page
  they arm an action, and a run tile takes no Ctrl+digit, so one press never does both.
  With the tile itself focused, use Up and Down to scroll by line, Page Up and Page Down
  by page, and Home and End to reach either end. Lists and Lookup keep their own navigation.
  Inside the tile, fields and controls take their own keys. If the focused tile is
  entirely outside the grid viewport, the first action key brings it back into view.
  A digit can still choose any action inside a visible Quick actions tile.
- **Cost.** A frame where nothing changed costs nothing in the count of notes, entries or events. A tile
  reads its data through the page's per-change cache and builds only the rows in view.
- **Rows.** A tile's list is the contract's rows (`tile::rows`), its only row helper. A kind declares its
  rows before they are drawn, as one `tile::RowList` made from each item's key (a player's id, a notice's
  reference) and the row's parts (`tile::RowParts`: its act as words, a link, its acts beside it, a menu); it keeps the
  list while what it shows does not change. The list makes each row's identity (`tile::RowId`): equal keys
  get their place among their equals and their count, so no two rows share one, and when the count changes
  all of them are new. No kind writes a count into a key. The kind gives each row's content, name and act
  when it is drawn, and the contract makes the row (its focus, its chosen look, its press) and draws only
  the parts the row declared. A row a kind builds by hand is a review fault. Only the rows in view are
  built, and the chosen row is the row with the keyboard.
  - **The keyboard goes with the item.** At a change of the list, before it is drawn
    (`RowFocus::follow`), the keyboard stays on its part of its item wherever the item moved, and the
    row comes into view. When the item is gone, or no longer has that part (a link that became plain
    words), the tile takes it, and Up and Down go on in the tile; after a change that leaves an item
    uncertain (one of two equal items went), Enter acts on nothing. When the kind gives no rows, the
    rows' state goes once.
  - **Controls in a row.** The contract makes the focus of every control in a row (its act's button, its
    one link, `RowControls::link`, which takes the link's act, its acts beside it, and its menu's choices)
    and names each element
    of the row by the row's identity, never its place, so a hover, a tooltip or a press in progress stays
    with its item. Each control owns its press from mouse down (`own_press`): the row does not start a
    press under it, a release over the control runs the control's act only, and a release anywhere else
    runs no act. Every part a row declares has its focus target in the row, an empty one when the kind
    did not draw it, so the keyboard never sits on a handle the tile does not track. A kind never makes
    a focus handle for something in a row.
  - **Look.** Up and Down move the keyboard to the next or the previous row and bring it into view.
    Enter or a press selects, opens or reads the item. A quiet button inside the ring (`tile::RowButton`,
    such as a Due notice's `Done`) has its own action. A row may have up to two acts beside it
    (`tile::Aside`, a Due notice's `Dismiss`, a
    player's two rests): the contract draws each as a quiet button outside the row's ring, so each ring
    holds one act, at the row's end, or under the row's words at their edge in a tile narrower than
    320 px. An act with no room for its words is an icon whose name is its hover and its accessible name
    (`Long rest for Brannoch Vale`). Tab reaches each after the row, its press is its own, and an act with
    a key has it while the row has the keyboard. An act that cannot act now is drawn off with its reason.
    Use one row height for a list of like items. In a narrow tile, reserve a line in each
    row for actions that move below the text. For notices of different lengths, use the same
    measured row bounds for drawing, scrolling and keyboard navigation.
    A row may have a menu (`tile::RowMenu`, drawn as a
    `LayerMenu`): a right-click on the row, and Shift+F10 or the Menu key while the row has the keyboard,
    open it under the row (`menu::open_popup`), and the kit's menu keys and focus rules hold. A row whose acts beside it go for want of room keeps them in its menu.
    A row's words start at the tile's text edge: the row hangs its padding left of it. No tile keeps a
    chosen index of its own.
  - **Foot.** A kind may give a line of its own controls under its rows (`Body::foot`, the party tile's
    rests for the whole party): one `Read` control high, its controls from the text edge. The contract
    draws it only beside rows, and only while the tile keeps one row with it. A kind offers a foot's acts
    another way too (a row's menu).
  - **Cost.** A frame where nothing changed does no work that grows with the rows.
- **Kept state.** A tile kind keeps no act state: a result, an Undo, a refusal or a draft belongs to its
  data's owner (the DM screen's file, a note's draft, the run, the trackers), and the tile's footer takes
  only lines that owner issued (a kept result of its store, or its typed answer; `tile::TileMessages`). The
  only state a kind keeps in its tile is view state: what lives while the tile lives (a scroll place, a
  caret, the keyboard), caches keyed by revisions, and values that name something in the tile's data (the
  shown tab's pin, a chosen item), which are stamped with what they were made from and read as empty once
  that changed (`tile::Stamped`). The types hold the kinds to it: each kept state is declared with
  `view_state!`, which takes only fields of a type with a `tile::ViewState` impl, and each such impl, the
  list of types a kind may keep, is a count in the design lint (`hand-view-state`).
- **Settings.** A kind that has settings gives a draft of them and its form (`tiles::Draft`,
  `tiles::settings_form`). The active tab's menu in Play and the gear or Tile actions in
  Arrange use `Change section…` and `Change actions…`. Name the dialog for its action.
  The full form offers `Cancel` and `Save` (Ctrl+S). Give Save a hint and accessible name
  of `Save section` or `Save actions`. The draft holds its target as it was. Save checks
  that target, changes the tab and offers Undo in the page footer. If a sync changed the
  tile in the meantime, keep the dialog open with
  `This tile changed in DM screen.json since you opened it.` and its choices under it, from its text: `Keep
  editing` (a second `Save` replaces that change), then `L`, then `Discard`; when the tile is gone, `This
  tile is no longer in DM screen.json.` and `Discard`. `Cancel` and Escape leave the file as it was.
  After a refused save, Escape keeps the local edit for the next opening, including a grid rename.
  The heading picker commits a choice directly. In the full form, require an explicit
  save. A path without a match needs the separate confirmation below.

Each kind has a least span, below which a resize stops, and a default span for a new tile:

| Kind | Title | Least (columns × rows) | Default |
| --- | --- | --- | --- |
| Current section | `Current section` | 3 × 2 | 4 × 5 |
| Section | The heading's words | 3 × 2 | 4 × 5 |
| Entry | The entry's name | 3 × 2 | 4 × 6 |
| Lookup | `Lookup` | 4 × 6 | 4 × 8 |
| Party | `Party` | 2 × 2 | 4 × 3 |
| Encounters | `Fights and groups` | 3 × 2 | 4 × 4 |
| Run | `Fight` | 2 × 1 | 3 × 2 |
| Quick actions | `Quick actions` | 2 × 1 | 3 × 2 |
| Due | `Due` | 3 × 2 | 3 × 3 |
| Rolls | `Rolls` | 3 × 2 | 4 × 4 |

### D&D Beyond rolls

The built-in screen has **Rolls** beside **What happened**. An Arrange preview keeps new rolls unread. On a saved grid use **Add tab**
or **Arrange → Add tile**. The unread count replaces the die beside Rolls in the same
space. Seeing the newest row clears the count. Up, Down, Page Up, Page Down, Home and
End scroll the tile.

Without a connection, offer a link to Settings. If the connected account needs a
campaign link, offer a link to Campaign. The DM can press Alt+R or the die beside
the connected account to read recent rolls. Open the list near the control used.
Escape returns the keyboard. During a fight one line in the header or turn strip shows
the latest result. Put Private before the total on a private roll and in the accessible name.
A reminder, a sync or save problem, or a refused Undo takes priority in
the strip. On the DM screen without a fight the result uses the grid band when the grid
fits. Select the line for history. A new roll never opens a panel, takes the keyboard or
makes a sound. While the DM reads older rolls the list stays still. Scroll to the top to
see new rolls. Hover over the die or the latest result to read the full report.

Keep the last 50 reports in memory for this campaign, account and session. Show the
newest first, with the local hour and minute of receipt. When D&D Beyond explicitly
reports advantage or disadvantage, omit the matching keep code from the dice.
Show **Rolls offline** in the rail while
the connection is down. Mark a lost connection and a reconnection once each in the
list. A routine token renewal is silent. Discard duplicate deliveries by message
ID and result position. Show each result the DM receives independently, including a
private result addressed to the DM. Mark it **Private**. Lead with the reported total
in a column beside the name. Use the accent on the newest total. Put the action beside
the name when it fits and the dice below. Never group, choose a die, match a target,
or change the fight.

### Current section tile

While a section is current, offer **Show current section** to reveal a hidden reader tab.
If the grid has none, offer **Add Current section tile** to add a tile in the first free
space with Undo. **Arrange → Add tile** and **Add tab** always offer **Current section**.
Play and Resume leave the layout alone. Move, resize or remove the tile in Arrange.
Each tab scrolls independently.
It keeps its place through Prep and starts at the top when the live section changes.
With the tile itself focused, Up and Down scroll one line, Page Up and Page Down scroll
one page, and Home and End go to the start and end. A focused field keeps its keys.

Read the live section from the session draft, from just below its heading through its
subheadings. Keep Markdown links and the scene's reminder. The play bar, **Show in play**
and **Resume** all set the same live heading. A **Section** pin keeps its own heading and
editor. Show the scene name above the passage. Group private reminders and their
actions below a rule. Resolve local links in the played note. A task press changes the
played draft, with Undo until the next edit to that note.

While the session waits, point to **Resume session** in the play bar.
With no session, Current section, Section and Fights and groups share one empty state
with **Open Session**. Say when the live note is missing or changed on disk.
If the note has no headings, offer **Open Session** to add a section. If the last heading cannot be
identified, ask the DM to choose a section in the play bar.

### Section tile

- It shows the words under one heading: **this session's** heading (by its words, in the note of the session
  being played, so the tile follows to the next session) or **a note's** heading (one note of the campaign,
  by its path). Choose `This session` or `A note`. Search by name or type a path. Choosing a
  match stores its path. Show whether the path resolves. Require **Save without a matching note**
  to keep one that does not resolve. Type a heading or choose it from the list in the
  form, above Save. The list uses the note the tile would show. `Save` waits for a heading, and
  for a path when `A note` is chosen. List each heading name once in document order. Mark a
  repeated name `Repeated` in the picker and explain why it cannot be chosen. Check typed and
  picked names against the latest note on Save.
- In Play, **Change section…** opens the headings of the active tab's note, with its heading marked.
  Choosing a heading updates that tab with Undo. **Add tab → Section** opens the same list for this
  session's note. The tile gets a tab when the DM chooses a heading. **Choose another note…** opens
  the full form for choosing the note or typing a heading. Keep **Change section…**
  in the tab menu. Give tab names priority over a second outline icon beside the title.
  For a missing note, open the full form directly. For a missing heading on an editable note,
  offer **Choose heading…** beside **Add the heading** to use an existing section.
  In a populated section, **Open note** goes to the session or the note in Lookup.
  Its tooltip identifies a read-only section. If Enter cannot open the editor there,
  the footer says why. Giving the keyboard to any section editor ends that message.
  The list starts at the current heading or the first heading.
  Up and Down move the choice, Enter selects it, and Escape closes the picker.
- One function finds the tile's note by its file: the note's one open draft when there is one (the note
  open on Session, including by path, or the DM's World draft),
  else the index's words, else why there is none. The tile and its settings read it. A path finds the
  note whose path is written so first (with or without its `.md`); else, in another case and with at
  most one `.md` taken off, only when exactly one note has that spelling: `Gate.md` and `Gate.md.md` are
  two notes. A frame reads only caches made once per change (the index's paths, the session notes by
  their ids): nothing on a frame goes through every note.
- Start the title with the heading as the DM wrote it. Append the note's name once
  (`Forced trips · Gate Mechanics`). For a repeated heading, identify the live note as
  `This session`.
- The body is the note editor as a window on the whole note, by the Notes panel's rules ([Notes
  panel](#notes-panel)), with an end as well as a start. Use `unique_section` to find exactly one
  match. The heading's own line is not in the window, nor are the blank lines under it. The title rule
  marks the keyboard in the words too. Limit ordinary prose to `LIST_MEASURE` in Play
  and Arrange. Let tables use the full width.
  - No key takes the caret out of the window: Up on its first row and Down on its last row stay, and
    Ctrl+Home, Ctrl+End and Ctrl+A act on the window.
  - The window is read again from the words at each change. When the DM types a heading of the section's
    level or higher, the section ends there, and the window keeps the caret's block until the caret leaves
    it: the words being typed never leave view. Only the DM's own edit in the tile does that: a caret that
    other words moved (a reload, a step made in another view) goes into the section as the words now give
    it, so the next letter never lands outside it. When the section has no line left (a sync took its
    last line), the window is the one place before the next heading: the caret stands there, and the next
    letter is a new line of the section, never a change of the next heading. The Notes panel keeps its
    own rule (Notes panel).
  - It is one more view of the note's one draft. The draft owns the words, their autosave and their one
    typing history: Ctrl+Z in the tile takes back the note's last text step, wherever it is, and a tile
    whose window does not hold that step shows no change. Ctrl+S saves the note.
  - The note editor's link picker works in the tile as in every editor: it opens at the `[[` or `/` in
    the tile, stays inside the window, and its link goes into the note's one draft. It belongs to the
    editor it opened in, and closes with it.
- If a saved heading becomes ambiguous, show `This heading occurs more than once. Rename it or
  choose another.` Show no section text and allow no edits through that tile. Offer `Open Session`
  for the open session note, even when the tile names it by path. Keep the draft open. For other
  notes, offer `Show file` for the exact file, including when the saved path omits `.md`.
- Check the section once per change of the note or heading. Keep the editor while the keyboard
  is in the tile's editor or its link picker, unless the heading disappears or repeats.
  Keep an active input composition in its editor until it ends, even if sync removes the heading,
  the session changes, the tile changes in `DM screen.json` or the session note moves.
  The editor is the composition's one owner
  (`tiles::Composing`, found once per frame): the tile stays on its note and heading, and Sessions keeps
  that note's draft open, so the composed letters land in the note's one draft where the DM composed them,
  never in another view. When the composition ends its letters are in the draft; the draft is saved
  (with any words not saved yet) before the tile follows to another note.
- With no such heading, the tile says `No “NPCs” heading in this session’s note` (or the note's name), with
  `Add the heading`, which appends it to the note as a text step, only when the note's own reading then
  finds it there; else the tile says `Splat cannot add it at the note’s end. Add it in the note by hand.`
  and changes nothing. A heading with no words under it (no line, or blank lines only) says
  `Nothing under “NPCs” yet.`, with `Write here`, which puts the caret under it (after a line break, a text
  step, when there is no line). Enter on the tile acts as the link. An old session's words are never shown.
- The body's scroll place belongs to the note and heading it shows: another session or heading starts at
  the top.
- Plain notes and package entries stay read-only in a section tile. The Reader shows the words under the
  heading without a caret. Edit a plain campaign note in World or Lookup. The tile and its heading
  picker show unsaved words and save problems. After a save they follow the index, which takes in
  the write a moment later. A clean note kept for Undo does not replace the index. Reading the tile
  does not delay a save when the last editor closes.
- When a World note cannot open, show the path and reason. If its file disappears, stop the tile
  and offer **Copy draft text** when Splat holds unsaved words for that path. If a save fails,
  keep the readable draft in view. Show why the save failed and where to press Ctrl+S to retry.
- A missing file stops only this tile. Name its path and suggest Change section. When an unsaved
  draft blocks the session note, say `The note open in Session has unsaved changes.` and offer
  `Open Session`. Keep that draft open. When the file changes under unsaved words, name the note.
  Link to `Choose in Notes` if the Notes panel is open and `Choose in Session` otherwise. For a
  World note use `Choose in Lookup`. Keep a focused World section open for typing into its
  local draft until the keyboard leaves it. If a session note cannot open, show its title, file
  name and `Show file`. Apply the same rule when the tile names the file by path. Session owns
  the draft in both cases.
- Ctrl+Shift+J writes at the end of What happened for the session in play. Prefer a
  selected tab. If the only matching tab is hidden, select it first. During text
  composition leave the active editor in place.
  Ctrl+J and the Notes button toggle the Notes panel. Enter on a focused Section tile edits its selected
  heading with that tab's caret.
- A roll table in the section keeps the Reader's roll control and its result line in this tile. Each tile is
  its own reader, so two tiles on one table keep two results. A roll writes nothing to the note.

### Lookup tile

- It is the window's one Lookup, drawn in the grid in place of the side panel. A grid holds at most one
  (`Add tile` blocks it with `This grid has the Lookup tile.`).
- In Play, Ctrl+K and the rail’s `Lookup` select the grid’s Lookup tab and focus the search
  with its words selected, including from Trackers.
- Links open in the selected Lookup tab and bring it into view. For a link from a
  sibling tab, Back retraces later passages before returning to the source tab.
  Ctrl+T switches to Trackers and back.
  Alt+Left goes back while the tile has the keyboard. When another tab hides Lookup or the
  grid has no Lookup tile, the side panel is available. During Arrange on a grid with a Lookup
  tile, Ctrl+K offers `Done and open Lookup` and Ctrl+T offers `Done and open Trackers`.
  The due count offers the same choice and keeps the requested notice.
  Keep Arrange open until the DM chooses an action.
- Use the same Back and Forward arrows and hints as the panel. Align search and the reader with
  the tile title.
- A tile has no Close, and Escape does not close it, so its help says only what Lookup finds (the panel's
  help adds `Press Escape to close.`).
- Lookup keeps its search, its history and its entry across a change of grid and of page.
- A second Lookup tile that the file holds on one grid is kept whole and says in its place `This grid has
  another Lookup tile. A grid shows one.` The first works. Offer `Remove this tile` with Undo.
  If the duplicate shares a tile, offer `Remove this tab` to keep the other tabs.
- A short tile shows one search result above its reader. Up and Down move between results.
  `Show all` expands the list to at most half the tile body. Enter makes room for reading.

### Placing a reference

Pin from Lookup, World, Library or the Session outline to choose a destination without leaving
the page. A pin to a section in a named file needs a unique heading. Check it again
on drop or confirmation. Keep the whole note available when a heading repeats.
The map starts on the current grid. Select a matching pin if one exists,
otherwise free space. Name the entry before the grid chooser. Keep the hint to arrows,
Page Up and Page Down. A change of destination clears a failed write. Offer `Try again`
after a failed write or `Refresh map` if the grid changed. The grid menu previews any
other grid without changing the one in play. In Play, the whole tile adds a tab. A free area adds a tile there, including
below the last row. In Arrange, the centre adds a tab and an available edge splits the tile.
Show only splits that fit every tab on both sides. Arrow keys move by position.
Page Up and Page Down visit every destination in order. Home and End go to the extremes.
Grow the map with the available height. Fold gaps with no tiles or offered places into
one row. Name the place in words, such as `Below Clues` or `New tile, top right`.
Keep the selected button in view, including the
edge of a tall tile. Double-click, Enter or **Pin here** commits the choice. Escape
returns to the source without a write. Dragging an entry over a grid shows the
destination before release. A split and its reference share one checked write and Undo.

Name a tile by its active tab and the number of other tabs (`Fight +2`). When labels repeat,
prefix each with its tile number in reading order. Use that name in grid previews, the map,
drag targets, swaps and removal controls.

Prefer a tab on the same grid with the same entry, or the same note and heading.
Choose free space to make a second copy. When a tile already holds the pin, its centre offers **Select existing tab**. Show `Already
pinned` with the grid and tile before confirmation. A drag to the centre offers the same action.
On the DM screen, reveal the destination tile once, even for an existing tab. When Enter
confirms a centre choice, give that tile the keyboard.
On another page, name the entry, grid and a neighbouring tab when there is one. Clear that
message when the page or layout changes. Selecting a tab keeps the last layout Undo and writes
nothing to `DM screen.json`. Another tile can have its own copy.
Each reader keeps its own table rolls and scroll. A link that brings Lookup to the front in
the same tile has Back to its source tab. Arrange also offers a swap between two boxes when
each tile fits the other's space. The swap menu explains when a tile needs more room.

### Tile tabs

- A tile keeps its position while the DM changes views. **Add tab** in the title line offers
  every tile kind and **Entry**. In Play, the search takes the title line. In Arrange,
  it opens in a dialog. For a view that needs a larger tile, give the minimum span in
  the menu. Arrange moves and resizes the box.
  Choose a tab in Arrange, then use its settings control. With several tabs, Tile actions
  moves or removes one. Use Remove tile for the whole box.
- A single tab supplies the tile title. With several tabs, their names fill the title line.
  Keep the controls beside the names in the same row at every width. Names use `Small`
  and keep one line. Give a short name only the room it needs before shortening a
  longer one. The active tab has the accent underline and the strip's one Tab stop.
  Left and Right switch tabs from there.
  Selecting a tab brings it fully into view. When there is room for a whole tab between
  two arrows, let the arrows scroll one tab at a time. For hidden tabs, keep the menu
  visible, list every tab and label it `N more`. In a compact strip show the count alone
  and explain it on hover. Reserve `+` for Add tab.
  In Play, reveal layout controls when the pointer or keyboard enters the tile, even for
  a single tab. Keep their space so the title and everyday actions stay put.
  A resolved pin uses the current name and keeps the saved name as fallback. Give repeated labels their
  source first. Number them only if the source also matches. Keep the full source
  in the accessible name and tooltip.
- Ctrl+Tab and Ctrl+Shift+Tab cycle while the tile holds the keyboard. The active tab's menu has
  `Move left`, `Move right` and `Remove tab`, each with Undo. A move keeps the selected tab and its ID.
  Removing a tab selects its neighbor. After the last removal, put `Add tab` at the text
  edge below `No tabs.` and offer `Remove empty tile` in the title line. Either removal
  offers Undo in the footer. Undoing a tab removal restores and selects the tab.
  When Undo of Add or Pin removes the tab shown, it restores the previous view.
- In Play, Ctrl+K selects the grid’s Lookup tab even when another tab hides it.
- A tab keeps its own scroll position and editor caret. Menus and entry search close when
  the tile or its active tab leaves. A section editor keeps its composition until it lands.

### Pinned entries

- A **pin** is an entry kept as a tab. It keeps the entry's reference in
  the file: the entry's key while one file has it, else its id. A tile's pins are few (the DM keeps
  a handful at hand), so the tile walks them.
- A pin shows its entry only while one file gives it. When more than one file has the pin's key or id (a
  sync conflict's copy, a second package with the key), the body says `More than one file has “Wolf”:
  a.md and b.md. Splat shows none of them. Keep one in Library.` with `Replace entry`. A missing entry offers the same action. The replacement uses the entry
  search, keeps the tab ID and place, and offers Undo. A tab already pinned cannot be used as a
  replacement. Show `Already pinned here` for that choice.
- **Add tab → Entry** or Alt+N opens a search field in the strip's place, with results
  over the body. Give the whole strip to the field, its clear button and Cancel. Restore
  the tab controls when the search closes. It reads Lookup's index and has its own words. Show up to eight matches
  and say when more match. Enter, or a press on a result, pins
  it as the last tab and shows it, written at once with the result line `Pinned “Goblin”.` and `Undo` in
  the shared footer. Escape clears a filled search first. Escape in an empty search or Cancel
  closes the field and gives the keyboard back to the tile. An entry already pinned is
  shown once and nothing is written. A result that more than one file
  gives ends with muted `In more than one file`. Include the status in the row's accessible name.
  A blocked choice keeps the search text, focus and selection. Enter again leaves the same reason
  in view. Move with the arrows or edit the search to choose a different entry. Arrange closes the search.
- In a compact strip, put the full entry name above its details. When Alt+N cannot
  add another tab, show the same size requirement as the menu.
- The body is the Reader, read only, with its live parts: dice, roll tables, links. A plain note reads as
  World reads it, every section with its roll tables. Plain notes, storylines and structured entries
  all use [tile prose](#the-tile), including summaries and embedded notes.
  A plain press on a link opens it in Lookup, at
  the link's heading when it names one. Ctrl with the press pins it as a new tab here.
  **Open in Lookup** uses the same route as a link. On a narrow tab strip, it goes into
  Tab actions so the strip stays on one line.

### Party tile

- One item for each player with the party bar's parts and its order of what gives way ([Party
  bar](#party-bar)): a 24 px portrait, the first name, the HP readout over its bar, temporary HP, the HP
  state's icon and word, then `AC`, `PP`, `Ins`, `DC`, then the player's conditions in the run's words
  and condition colour (`Bless 9 · Prone`). Reserve a count (`2 cond.`) before fitting optional
  numbers. Show the names when they fit. Focus and hover show all conditions. Keep AC
  beside the count when the HP state can use its icon alone.
- When the table fits first names, the items are rows of one `Scan` height, each on one line, and
  the rows are a table: each part starts at one x in every row (the name, the HP readout, a slot for
  temporary HP and the HP state, then `AC`, `PP`, `Ins`, `DC`), so the DM reads a stat down its column. A
  column is as wide as its widest value in the party. A row without a part leaves its place empty.
  When only initials fit, wrap if all rows still fit above the foot. Always wrap if even
  initials do not fit. Put the name above HP and add a line for stats when there
  is room. Otherwise the condition count goes beside the name or directly below it,
  above HP. Keep each first name that fits, including the part of the surname
  that tells players apart. A condition count or long HP readout never shortens
  another player’s name in a wrapped row.
- Up and Down move between players. Enter or a press opens the sheet on Party. Items that do not fit scroll.
- Put the HP source in `Small` at the end of the title. Keep a short sheet age such
  as “Sheets · 3h”, then a sheet icon and the age. In the narrowest tile give the
  source its own line if a whole row still fits. Hover gives the full status.
  Keyboard focus on a player shows the same details as hover, including a failed
  read and the last successful read. Opening a menu clears the preview.
- **Rests.** When the full table and conditions fit, show the player's short and long rest
  icons beside their stats while the pointer or keyboard is on the row. A blocked rest
  keeps a visible control with its reason. Mark menu choices that ask with `…`.
  The row's menu always holds them with any reason they cannot act, then, after
  a rule, the party's (`Rest party (short)…`). In the foot, put `Rest party` in muted `Small`
  before the same two icons. Hide this line if its label and both buttons cannot fit
  or if hiding it makes all players visible. Keep both rests in the title menu.
- **Party rests.** Without a connection or linked players, use the longest label that fits
  beside both actions. Try `Rest party in Splat only`, `Rest in Splat`, then `Local rest`.
  Add the event to the session in play with Undo. A long rest gives full starting HP. A short
  rest spends no Hit Dice. Skip confirmation and leave sheets alone. A rest for one player
  requires a linked sheet.
- Block a party rest when there are no players, no session in play or no readable Timeline. An
  open fight or a pending rest blocks all rests in the tile. Give the reason and check again on
  press. A sheet that has not loaded or has changes on the way waits. Count only eligible sheets
  in the confirmation, name any failures and block sending when no sheet can take the rest.
- **Sending a rest.** Ask in the DM screen's footer before sending to D&D Beyond. Name the
  rest, count the sheets, name anyone skipped and warn that D&D Beyond
  cannot undo it. If the list changes, ask again. Say when the rest spends no Hit Dice.
  Put `Cancel` first. For one player's short rest also offer `Choose Hit Dice…`.
  This closes the question without sending and opens that player's sheet in Party.
  Keep Combat sync at the DM's setting. With sync on, open the short rest form after
  reading the sheet. Put the red `Take long rest` or `Take short rest` after `L`.
  Close the question when its tab leaves.
  A confirmed party rest adds its event at the end of the session in play (a long rest with the
  full-HP ruling). Each eligible sheet gets the rest once, outside any sync (`combat_sync::send_once`).
  One player's rest goes to that sheet only and adds no event.
- **The plan's Rest menu.** On the session in play, `Rest party` uses the same rules and
  asks below the Add strip. Reminders and historical entries never send a rest.
- **One sheet.** In Party and Correct, reveal the rest form when it opens. Show whether the
  proposed short rest spends Hit Dice. Name the character before sending to D&D Beyond.
  After a confirmed long rest from Party or the DM screen, use that sheet in place of the
  character's last fight for starting HP until a later fight supplies their HP.
- **Its result.** The rests own one result (`crate::rests::Rests`), in the DM screen's footer while a
  party tab shows and, for the party's rest, in the plan of the session being played: `Added “Long rest” to Session 4. Everyone starts
  the next fight at full HP in Splat. Sending it to 5 sheets on D&D Beyond.`, then `D&D Beyond took the long rest for
  the party. Undo takes it off the Timeline only.` with `Undo add Long rest`, which removes the event only. It
  holds the Timeline's own add result (`Book::record_added`), as Trackers' `Add to Timeline` does, and its
  Undo is the Timeline's (`Book::undo_added`): the Timeline's part and its Undo last while the event is
  as the add left it, in the book and in the file, and a refused Undo opens the line with why. Undo takes
  the event only: the result keeps what the sheets answered, and the answers still to come. In the plan
  combine that event's Add line and its sheet replies below the Add strip. Name the event on Undo
  and explain its scope while waiting and after a successful reply. One player's result has no Undo. The sheets that
  did not take it are a fault line of their own with each one's reason, which its close icon ends. A
  change of campaign waits for D&D Beyond's answer.

### Encounter tile

- It lists the session plan's fights and groups that are still to come, in the plan's order, as two-line
  rows: the name, then the plan row's second line. A group's second line starts with `Group ·`, on the tile
  and on the session plan alike (one function makes it). A fight that may still go on does not say `Ended`
  on either: its line reads like `Party won · Round 3`.
- The rows are those of the session being played, read from its note's file while the Session page shows
  another session. The tile changes no selection: the Session page keeps its session, with its results and
  their Undo. Choosing `Edit group` or `Open Session` selects the session in play.
  If the file cannot be read, show a warning, name the file and say to check it and open it
  in Session. If two files claim the session, name both and advise merging the notes and
  keeping one copy in the campaign.
- A fight's row has `Start fight`, `Resume fight` for its paused run, or the strip’s return action while its run is open.
  Use `Back to setup` before combat, `Back to fight` during combat and `Back to results` after it.
  The last fight that may still go on has a row of its own with `Continue fight`. Each is the plan's
  own action and opens the Run page. While the plan cannot start a fight, mark the button with a lock.
  Hover gives the reason. Pressing the button puts the reason in the shared footer. The next
  action clears it. `Back to fight` stays. A group's row has `Edit group` before a fight and
  `Add to fight now` while a fight is open, with `Edit group` in the row menu.
  The add button adds the group at once, stays here, and leaves `Added “Wolf
  pack” to the fight.` with `Undo` in the shared footer. The add is written to the run's file before the
  roster shows it: when the file changed on disk, nothing is added, and the footer says why. That Undo first checks the run's file: when it
  holds the add's own save, the bytes from before the add go back as for any step, and only then does the
  group go out;
  when it holds anything else, Undo changes nothing and says why in the footer. A later save of the run
  (a later step, a revised Prep, `Save as a new file`) ends the add's line and its Undo.
- An encounter action's refusal shows in the shared footer while its tab is active. The next encounter
  action, a change of grid, Arrange, or a campaign switch ends it. A refusal from pressing Undo in the
  shared footer belongs to the run. The next Undo attempt, the next run step, or resolving the run file
  ends it. It stays available across grid and tab changes while its result still holds.
- Every action of the tile, its name links too, shows its target or says why not where the DM looks: an
  encounter's name opens it in Lookup, on the row of the fight that may still go on too while the campaign
  has its encounter. A group's name opens the group in Lookup.
- Use a quiet button with a visible verb at every width. Put it below the name and
  detail in every row when the content is narrower than 320 px or the longest action
  would crowd the name. Give a hint when a blocked action needs an explanation.
- Up and Down move between rows. A click or Enter on the row opens the encounter or
  group in Lookup. Only the separate button can start or change a fight. Tab reaches
  the name link and then the button. The keyboard follows its plan line. When a change from outside
  adds or removes lines before it, the keyboard stays on its line; when its line goes, or its line can no
  longer be told apart from another of one name, the keyboard goes back to the tile. The link keeps the
  keyboard by its line in the same way, and when its name stops being a link (its line now names two
  files), the tile takes the keyboard. The rows contract owns all of this (Tiles, `tile::rows`).
- A plan line that names two files (two encounters or groups of one name, an encounter and a group of one
  name, or two encounter or group files with one id, as a sync conflict leaves them) shows a warning mark, the name without a link and `2 files match:`
  with both paths in hover. The row and `Open Session` open the plan where each path has a line of its own.
- With no session note, show `No session note is being played.` and `Open Session`. If there
  is a plan but no fights or groups remain, say `No upcoming fights or groups.` and offer `Open Session`.

### Run tile

- Lead with one line per side giving its count and HP states (`Party 4 · 1 bloodied`).
  Keep turn reminders and name the participants at 0 HP or bloodied. The strip gives
  the round, turn and next name. Enter or a press on the summary or the strip’s return action
  shows the Run page. With no fight open, offer `Open Encounters`.

### Quick-action tile and Due tile

- **Quick actions.** The tile shows the quick actions chosen in its settings (a checkbox for each quick
  action in play). Keep the checkboxes in tracker order during selection. Show the chosen
  actions separately in key order with their digits and Move up and Move down controls. Moving an action swaps its digit with the adjacent action. The buttons wrap in key
  order. If two selected actions have the same label on different trackers, include the tracker
  name in both buttons, hints and amount prompts. In narrow tiles shorten the heading to
  `Actions` or `Quick` and reduce the padding before cutting the label. Each chosen action resolves by one function
  (`QuickActions::resolve`) to one action, several, or none, and the settings, a press, a digit and the
  result's owner all take that one action. Two actions of one tracker with one label are told apart by
  what they do (`Tip (+2)`), never by their place, so an edit that moves one never makes the tile press
  the other. A removed or changed action shows as missing. A press uses the Trackers action.
  When it asks for an amount, keep the
  name beside the field in the button's place, as in Trackers. Only the view that opened the field
  draws it and gives it the keyboard. Show the result and `Undo` in the shared footer.
  The digits 1 to 9 press action N while the tile has the keyboard, and
  then each button shows its digit, muted, before its words (faint at other times, so no button
  moves); a digit typed in a field is the field’s, and
  while an amount field is open in any view no digit presses anything. Keep the digits
  faint, say `Number keys paused` and offer `Return to amount` for a hidden Trackers field. A chosen action no longer in play
  keeps its place as its name with `(not in play)`, in muted `Body` and not a button, and its digit does
  nothing; the later actions keep their digits. One whose label now names two actions says
  `(more than one action has this name)` and presses neither. With none chosen, show
  `No quick actions chosen` and `Change actions…`. Arrange shows the chosen
  labels in order, with their actions disabled. When the title does not fit beside the controls,
  show the number of actions above the labels and give the full title on hover.
  A tile holds nine actions at most, one for each digit key (`screen::Nine`: only the first nine of the
  file's list and a tick with room fill it), so its buttons are a list that stays small by this rule. With
  nine ticked, the settings block every other box (`A tile holds nine quick actions.`). A file that names
  more (an edit by hand, a sync) keeps them as it has them: the tile shows the first nine and one muted
  `Small` line (`This tile shows nine. 3 more are chosen.`), the settings say the same and that the rest stay in the
  file, and Save writes them back after the nine. Scroll the choices and key order
  separately. Keep Save and Cancel in view. The saved format does not change.
- **Due.** Measure each notice at its available width. Reserve the controls and, when
  space permits, a separate line for checked changes. Give the notice as many lines as
  it needs up to the remaining height of the tile. Hover shows the full text. Keep these
  measurements until the ledger or available room changes. In a narrow tile put the
  controls together below the notice and shorten
  `Open in Trackers` to `Open` when needed. The row, Enter and the link all open the
  notice in Trackers. When a checked change would be cut, replace `Done` with
  `Review` to see the full list in Trackers. Only `Done` applies changes. Put `Dismiss` inside the ring
  when checks are proposed. In a narrow tile use the row menu. Delete does the same.
  Name the count and series in the grouped dismissal menu as in Trackers. Show `Day notices paused` with an
  `Open Trackers` link when the clock is unavailable. Keep working value notices.
  With nothing due and no fault show `Nothing is due`. Both tiles point to Trackers
  for repair when the ledger or rules cannot be read.
- **Their result.** The trackers own their newest result (`trackers::view::kept`). The shared footer
  shows it when a shown tab offers its action or it came from a DM screen tile. A press carries that
  result's ticket (`Trackers::press_footer`). Keep `Add to Timeline` available from the shared
  result, even with Trackers closed. As in Trackers, `Show notice` opens the first notice
  that this value change raised and that is still due. A reason for an action that recorded nothing belongs to
  the originating view. A tile's reason ends when its tab leaves, the ledger changes on disk, or the
  trackers receive another action. In Trackers and the shared footer, put the refusal first.
  With a refusal or invalid number, label the earlier result `Last saved` and keep Undo.
  Only the originating tile takes Ctrl+Z for its action while its tab is visible. The footer
  keeps the Undo button when the tab is hidden.

### Order of work

The page and its file come first; then each tile kind is its own change: section; entry and Lookup; party,
encounter and run; quick actions and Due. Until a kind is built, `Add tile` does not list it.

## Party

Emphasize lost HP in the ribbon, the party bar and the sheet. Keep the column labels over the
ability and skill lists. Align their rows without rules between skills. Use gold serif headings for
Actions, Spellcasting and Traits. Give the smaller groups below abilities the same gold in `Group`.
Keep spell levels in the text colour beside their slots. Fill remaining spell slots with
`muted` and leave spent slots hollow. Keep the other resource markers in the accent colour.
An open spell keeps its normal name colour, selected fill and warm mark along the left edge
when keyboard focus moves away. The mark spans the tile, including its Roll row.

A sheet’s labelled fact has one form, `Label: value`. Multiple values follow the colon, joined by
` · ` (`Coins: 12 cp · 40 sp`). Use `kit::fact::fact_line` to draw these lines (ruling M5).
The kit adds the separator. Omit empty values and their dots. Use `Resistance: —` when no value
remains. Trim each value and reduce runs of spaces to one.
A line breaks only at a space that does not follow a dot, so
every dot stays with the word after it, also a dot inside a value. A word wider than a line breaks between whole
characters (graphemes, so an emoji sequence stays whole), never right after a dot. So no line ends at a dot, in any
script. The fact is a label whose text is the plain words: the DM can select and copy exactly those words (the line
breaks are not in the text), a screen reader can focus it, and its accessible value is the same words.

In Run, use `kit::fact::score_line` for Combat, Ability scores and Passive scores & movement.
Give short labels the same width and use muted Small type. Keep the number readable.
For an ability check, put the label and score (`Str: 18`) beside the modifier (`+4`)
with an `S` gap. `RollNumber::score` uses `kit::fact::roll_tile` to put both in one button. Only
the modifier is underlined. Include the score in the hover and accessible name.

The `fact-owner` lint checks for local copies of the label format, value separator and roll tile.
It follows chains of local bindings within one function. Review joins and labels built across
functions or inside closures.

Run keeps its six sheet pages. On its Overview, read Combat and Ability scores across six,
three or two equal columns. Saving throws and skills fill two or three columns from top to bottom.

Party keeps the character’s stats on the left and tabs on the right, including at 960 × 640.
Give the columns independent scroll. Keep the tabs directly below the ribbon so that changes in
conditions, skills or a roll never move them. Use six rows for ability scores, checks and saves.
Keep each score and check together in one `RollNumber`. Use the row form for aligned checks,
saves and skills. Put the eighteen skills in one alphabetical list next to the abilities. Show
proficiency, expertise, half proficiency, advantage and disadvantage with their full meanings
available from the keyboard. Keep movement, defenses, senses, resources and training under
the abilities. The ribbon supplies the HP, AC and comparison scores. Use `ft` for distances
and words for death saves.

The five Party tabs are **Stat block**, **Equipment**, **Features**, **Background** and **Sync**.
Use the small segmented control when the regular labels do not fit. Put any remaining choices
in More. The Stat block uses the shared `kit::action_tile` control. A spell with an attack has one place
in the spell list, with separate ways to roll and read. Keep character actions and their sources,
common action links, traits, and casting details available. Put each level and its slot
markers above its spells. Use `Heading`, with `S` before the markers. Show “No slots left”
when a pool is empty. Leave `XS` below the heading and `L` between groups, without rules.
Use fixed 160 px spell columns. Three fit in one reader measure with `XS` gaps.
Start each row at the left and leave unused columns empty. Show range, casting time,
concentration and ritual when known, including on cantrips.
Open one spell per character below the stat block. Put it directly below filtered results. Scroll a long block independently. Give the reader a raised
background. Use a full-width title band in `hairline` with the spell name in `Section` type
and the normal text colour. Keep the name, level, Close and any Read in Lookup link in the
band above the scrolling facts and description. Let short text take only the room it needs.
Keep pools with no spells, Pact Magic and unknown levels distinct. At wider measures put
actions and spellcasting side by side. Keep controls close to their headings and say how many
attacks appear under Spellcasting.
Keep technical details at the end of the Stat block.

Use `FoldHeading` for entries. Tab reaches a control. Enter or Space opens or closes it.
Keep each entry’s open state with its character and page, even when a filter hides an earlier
entry with the same name. On Stat block the magnifier opens a search across actions, spells
and traits. In one column, show matches first and restore the overview’s position on Clear. A spell in the Stat block or the linked sheet’s Spells tab uses the shared spell display.
On the linked sheet’s Actions tab, show the matching spell on hover or keyboard focus.
Keep each copy’s casting level, save DC, ritual limits and restrictions. Show the base
casting time separately for a ritual-only spell. Combine identical copies, then pair repeated
names with attacks in sheet order before sorting or filtering. A zero distance without a
named origin leaves the range unknown. When only the attack supplies a range,
show it on the card and in the open description. On the linked sheet’s Spells tab, bring the new description into view
without closing earlier ones. On Actions, a press still uses the sheet’s attack.
Keep the sheet’s description, even for a custom spell or two spells with the same name.
Only a supplied attack can roll. Keep the field above the scroll. On Equipment and Features show the filter for
more than eight entries. Count matches in their own groups. Mark levelled spells with
`Always prepared`, `Not prepared` or `Preparation unknown` as needed. The exact search
`prepared` includes always-prepared spells. Accept the other marks as exact filters too.
The exact filter `ritual` includes ritual-only copies and spells that allow ritual casting. Search the spell’s displayed facts,
including school, components and the attack’s dice and range. On a closed spell show the
matching fact. The exact filter `concentration` finds spells that require it. Use `Concentration: No`
for spells that explicitly say no. Cantrips have no preparation state. Clear the filter on a change
of character or tab. Keep the spell filter menu beside the text field on both Party and Run.
Check the active filter in the menu, including an exact filter typed in the field.
A menu choice replaces a typed filter. Keep any separate search words. Give the field and
the menu choice their own Clear controls. Keep the menu available with no matches.
The latest attack, check, save or skill total takes the class line. Keep the full roll in the rail
and on hover. Every roll target and description stays in place.
Spell help says “Spell text shows the printed numbers. Splat does not work out upcasting or
this character’s own bonuses.”

Give the Party header one `Combat sync` switch for all linked sheets. Apply it at once and
remember the choice per campaign on this computer. The encounter editor uses a checkbox for
the next fight. In a fight use `Start combat sync` and `Stop sync`.
`Refresh party` reads the latest sheets and leaves that choice alone.
Put `Sync` last on Party. Keep it selected and keep its sections open across character changes.
Keep the name, last successful read, permissions and sync state above the scroll. Offer `Read now`
even with sync off while connected. With sync on, use that tab to edit and resolve conflicts.
From Equipment, link to the character’s coins and items on Sync. Open and focus the selected
section without starting sync. Hide empty sections. Use `Coins` and a single `Inspiration` checkbox.
Align help with the left edge.
Show spent slots and limited uses with the amount left and the capacity, where known.
Omit levels with neither capacity nor use. Show an invalid number’s correction in the note column.
Conflict actions name the value and its destination, including temporary HP when it differs.
Use one confirmation dialog for `Short rest…`, `Long rest…` and, at 0 HP, `Restore to life…`.
Keep the recovery controls behind it. Offer Hit Dice for a short rest. For a restore, offer
1 HP or full HP and repeat the choice on the send button. Show one correction at the affected die.
When the choices are valid, name the character and D&D Beyond and say the action has no Undo.
Put Cancel first and the destructive action last. Escape cancels. Before sending, check that
the same character can still take the action with the choices shown.
From the DM screen’s Party tile, `Choose Hit Dice…` opens that character’s Sync form after a read.
Leave Combat sync as the DM set it and wait for confirmation before sending anything.

On Party and in a fight, ask before stopping with work outstanding. Name the characters with
unconfirmed edits, the requests waiting to go and those that could still finish. Pause new
requests until the answer. Keep local values when stopped. Read the sheets again before
sending updates and ask about differences. Never replay a rest or restore. If an older draft
stopped one character, keep the entire party off until the DM turns Combat sync on.

Keep each unconfirmed change with its local campaign, linked campaign and character. Switching members
leaves writes and replies with their owners. A rest waits only for the affected members. Keep pending
values in a local draft, including when sync stops, a member leaves the party or the campaign is
unlinked. A rest draft also belongs to its linked campaign and character.

Offer `Unsent sheet changes` in the Party footer and in the rail after an offline restart.
Keep the Party header during review. Put actions for the whole party above all the sheets.
Explain once that turning on Combat sync lets the DM compare values for the party.
Show each character’s name, the values and the action the DM can take. Offer `Connect D&D Beyond`, `Open Link and folder`, `Refresh party`,
`Turn on Combat sync` or `Open Sync` as needed. Use the current roster name when available.
Use IDs only to distinguish namesakes, including in the close prompt and accessible action names.
Keep a discard result for each sheet until dismissed, another edit to that sheet or a campaign change.
Use the run's sync status words on linked rows that need attention. An ordinary write on the
selected sheet uses its sync status. Wait for a rest or restore reply before a
campaign switch. If the DM closes Splat first, name the character and explain how to check. Ask before
discarding a stopped or read-only sheet’s local changes. On return, compare with the first sheet read.
Ask before sending a different value, including when the sheet becomes editable again.

The Party header puts the connection after the controls. Reserve room for the linked sheet’s
status so the first read, a failure and a retry leave the header and sheet controls in place.
Show the read age for a visible linked sheet, including when Combat sync is on. Name a conflict,
read-only access or a paused sync while it applies. Keep the card subtitle during a routine read.
Use `Reading…` for a read, `Sending changes…` for a queued edit and `Waiting for confirmation`
for a submitted change.
Party and Run share the sheet status. Use `Matched at last read` when committed values matched
the sheet at that read. Use `Unsent sheet changes` for edits Splat could not send. Explain that
Enter or leaving the field applies a valid number. An invalid number stays in the field for correction.
Show progress on a first read and offer a retry if it fails. Keep the last read time visible on a
failed sheet and on its row. On a first failure group the cause, retry time and Refresh together.
Keep errors for existing sheets in the footer. When signed in, keep `Refresh party`
on manual forms in linked campaigns. Disable it with the remaining retry time during a delay.
When signed out, replace it with `Connect D&D Beyond`. Its hint names Settings and gives
Alt+Left to return to Party. In an unlinked campaign, keep the connection or campaign link
action available after a guest joins.
Keep the sheet’s `D&D Beyond ↗` link next to the class line, even when a roll takes its place.

Put characters in one horizontal ribbon under the Party header. Give it one keyboard stop.
Left and Right move between members, Home and End reach the ends and Enter opens the member.
Show the keyboard hint while browsing other members. Clear it when the DM chooses one.
Use `Keys::strip` to scroll overflowing cards by wheel, trackpad or scrollbar. Scrolling alone
keeps the current sheet. When the chosen card leaves the viewport, show the character’s
name on the class line. If Lookup hides the ribbon, put HP and the comparisons under the name.
Mark the member picker with a magnifier. Include `Find member` when space permits.
A choice from the member picker, history, Session or the DM screen
brings the chosen card into view. Keep the inventory button fixed outside the scroll.

Show the portrait, name, class and level, HP and its bar, temporary HP, AC, PP, Ins and DC.
Use `—` for missing comparisons. For linked members and guests, take current, maximum and
temporary HP from the open fight first, then the session and then the character sheet.
Show the source and keep sheet edits separate from fight HP. Show open fight conditions for guests and linked members.
Label fight and sheet conditions separately. Search both sources until the fight ends.
Include full names, passive scores, unsaved edits, guest status and HP source in the accessible
description and on focus or hover. During an HP conflict identify the last full sheet when
it supplies the roster value. Sync edits the linked values.

While connected to a linked campaign, offer **Party inventory** at the right end with the loot
icon and the stack and container counts from the last read. With no members offer it in the empty state.
Opening inventory uses the same unsaved-work guard as opening a sheet. **Refresh party**
reads an open inventory too. Where space is limited, inventory replaces the stats on the
left so the DM can compare it with Equipment. When three panes fit, keep inventory on the
right beside the sheet. Keep both stats and spells in view. Give long lists room for two columns when possible.

In that pane, **Add item…** opens the campaign’s D&D Beyond catalogue. Use a searchable key list
for the catalogue and the party inventory. Use 24 px stock rows with compact steppers. Show the inventory filter above eight rows.
Use Title type with the loot icon and D&D Beyond underneath where space permits.
Reserve the first 120 px for **Add item…** or **Inventory** with a back arrow. Keep the filter
in place as the action changes. Show **Add…** or **Choose…** on each result.
Below 500 px, let **Filter party inventory** take the title’s place beside **Add item…**.
Keep both lists within LIST_MEASURE. Show how many copies the party holds beside catalogue
results. Add kind and rarity when space permits.

Group stacks by mapping id. Use Name type for **Loose items** and the containers. Put the stack count
beside each container name and a hairline after it. Leave S above the next group.
Keep empty containers muted. Keep the arrow in its own column and indent item names by
`S` from the container name. Put charges or a reason beside the name and the quantity alone at the right.
Use Read rows (28 px) for stacks. Reserve the selection fill for
the active row. Mark unavailable items with a warning icon and words. The arrow and
row menu collapse or expand the contents. With the keyboard in the unfiltered list, Left
folds a container or moves to the parent. Right opens it or moves to its first item.
A search includes collapsed groups. Clearing
the search restores them.
Give containers with the same name distinct labels everywhere, including **Put in**, the
confirmation and the result. A filter matches the container name as well as the item name.
Show the location on filtered stacks so it remains visible when the heading is absent.

From 760 px of pane width, use two columns for groups of at least 12 stacks in the unfiltered
inventory. Read down the first column and then down the second. Align the counts in shorter
groups with the first column. Keep headings and the filter results at full width.
Use `KeyList::two_columns` with `Keys::measured`. The list scrolls by line, while the keyboard,
selection and menus follow each stack by id, including when the splitter moves.

Reserve a quiet **+** at the right edge of each eligible container. Show it on hover
or keyboard selection. Name it **Add item to <container>** and offer the same action
in the row menu. Show the destination in the catalogue. Use that default for each
add until the DM leaves the catalogue. Mark packs and containers **Loose items only** in a bag's
search results. Offer **Switch to Loose items** for that add. The main **Add item** starts in **Loose items**.

Hovering or selecting an ordinary stack puts a Stepper in place of its quantity.
Use `stepper::resting` with the same well width so the digits, item name and status
stay in place. Keep the item’s location or status visible. Confirm below the list with the name,
location and old and new counts. Put actions beside that summary. Keep the question visible when scrolling, filtering or collapsing
a container hides the item. At zero, ask to remove all copies. For every new total, say that the
change goes to D&D Beyond and has no Undo. Cancel keeps the original count. Never send on blur.
Custom items, containers and protected items have no stepper.

A click on the name or Enter selects the item. Delete or **Remove…** in its row menu opens
the confirmation. **Keep the item** has initial focus. Show the count on the action and offer
**All copies** for a partial removal. An occupied container opens details with a reason
and Close. **Put in** offers **Loose items** and eligible containers for ordinary adds.
Check the item, count and destination against the confirmation before sending a change.
Keep the catalogue search after a confirmed add and the inventory filter on return.
Back from another page returns to the open inventory, its filter and scroll without sending a change.
Opening a member keeps the inventory and pending count. Where both panes cannot fit, show the
member. Returning by the roster or history restores the same list, search, destination and
adjustment. If an item was selected, the keyboard returns to that item.
If a background read fails, keep the add, count, search and destination. Wait for a successful read before sending.
If an add is uncertain, clear the filter and expand its destination for inspection.
Escape cancels a question, leaves the catalogue or returns to the roster. A background read
keeps the rows in place and the active stack follows its id.
Keep the last action result in the Party footer until dismissal, the next inventory action,
a change of campaign or a change of sign-in.

The Party page's notices and results that come and go sit in the page's one footer, below the list and the
sheet: the errors first (the party's read, a character's read beside its kept edits), then a replaced sheet's
result, the local-edit notices with their actions, the storage warnings and the stopped-sync notice. So a notice
that comes, Replace, or a close icon moves no member row and no sheet. Each bar starts at the pane edge; Dismiss
sits at the right end of its first line. Every dismissable Party notice (stopped sync, a replaced sheet,
a combat sync action's result) has this one form: the close icon at the right end of the first line, never a
word. The member list keeps the scroll bar's
lane whether or not the bar shows, so its rows and header columns never move. A combat sync action's result sits
in the sheet's footer, below the sheet's scroll area, with its close icon, so the result, its dismissal and the
next read move no field. In Sync and Correct, show **Reading…** beside **Read now** during
each read. Keep Read now and the value controls in place when the read starts and ends.
Show the actual retry delay after a failure. After a lost rest or restore reply, name the next read.
Do not imply that the operation will repeat.
The sync panel's help keeps the reader measure. Sheet pages use Small tabs on one line, with later pages in More.

Bind focus and Replace to the same character and check the conflict again before acting.
Local-edit notices measure the full message inset, including its bar, icon and gaps. The Party header owns `Connect D&D Beyond`, except while a signed-out local-edit notice shows: then the notice's secondary `Connect D&D Beyond`, before Show file, is the one way to connect, and the header shows only the state (`Not connected · Sync paused · Last read 3 h ago`). One action has one control and one name on a screen. Signed-out notices say replacement keeps the DM’s version as a copy. Local-edit warnings name the character and say replacement keeps a copy. Keep each notice within `LIST_MEASURE`. Actions follow its text after an `L` gap, or wrap below, aligned with the text. The affected row says Local edits; replacement names the character, offers Show file for the kept
version and Dismiss.

An empty Party says `No characters yet` and offers one primary `New character…`. Use the
same name in the roster header, on retry and for Ctrl+N. Follow it with Connect D&D Beyond,
Open Link and folder or Refresh party as appropriate. Show the bordered
header action once there is a member. Use the main space for the first form. Omit the empty
roster and its headings. Remember the last character opened in each campaign on this computer.
On restart, show a recovered draft first. If the saved character is missing, use the first available member.

Use a portrait or icon, a Title and a kind line for each pane. A manual form says `New character`
or its saved name and `Made by hand`. Label current HP from a fight separately. Focus Name
on `New character…`. Reserve a line below the save row for the required fields or the first correction.
Align Level and Class to the columns below them. Keep the unsaved mark in the roster.
A guest stays in the party and counts toward encounter budgets until removed.
Use `Maximum HP`, `Initiative modifier` and sentence case for each passive score. Align the
two rows of stats by column. Keep fields and [the save row](#the-save-row) within `READER_MEASURE`.
Use `Ctrl+S` for Save and lock the campaign switch while the form has changes.
Opening a member from the list, Session bar or DM screen uses the
same check as `New character…`. If an edit blocks the switch, keep the form open and say
`Save or discard this character first.` When Save fails or the file changes, replace generic
switch guidance with the file name and recovery instructions.
When a note changes outside Splat, refresh a clean form with the row. Keep a changed form
and name the affected file. Show current values beside fields that differ. Disable Save and
Ctrl+S until the file and draft agree again. If Save finds a changed note, keep its path and recovery advice
in the error even after a blocked switch. A note with two
classes shows its class and level read-only, with `<name> has two classes. Edit them in the note.`
under them. While two notes hold the character (a sync conflict), Save refuses with `Two notes hold
<name>. Keep one and delete the other, then save.`, and the values and both files stay. Discard puts the saved values back and says `Discarded the draft.` with
`Undo discard of <name>` (`new character` for a new one) in the Party footer, until the next edit, Save or Discard
of that form or a change of its note. A Discard of another member leaves it. Undo restores only
the fields the DM changed. If both edits affect the same field, keep the original draft and
refuse to overwrite the note. If the note is missing, unreadable or duplicated, Discard asks
first. Offer `Keep editing` before `Discard anyway` and explain that Undo is unavailable.
A new character’s Discard empties the form. Cancel returns to the previous member.
Use a back arrow on `Party` in both the review and the narrow pane. Leave `M`
between the Back line and the pane. Where the page cannot fit both columns (Lookup open in a small window), the open form, or the sheet of a member chosen in the list or the party bar, takes the list's place,
with the quiet `Party` above it, its arrow inside the pane's text edge, which waits like
`New character…` for unsaved values. With no pane open, the list takes the page’s width.
A member made by hand has a quiet `Delete character` beside the form title, the Delete key
on its row and `Delete character` in its row menu.
A linked member has none. Delete waits with `Save or discard
this character first.` while that member's form has unsaved values. Delete removes the note only while it holds
the bytes Splat read, and leaves `Deleted <name>.` with `Undo delete <name>` in the page's footer, one per member,
until its Undo or a change of campaign. Undo writes the exact bytes back where no file stands; a file there stays,
and the line says `The character <name> was not put back into Characters. Another file now stands where the
character note was. Move the other file away first.` Omit the earlier `Deleted <name>.` after
a refusal. Its portrait, in its row and the party bar, is the
first image its note embeds outside code (`![[ana.png]]`), found as Obsidian finds it; a missing image, two
images with that name or a file that is not an image shows the initial. Its row says `Guest` for a guest. A note in
`Characters` that Splat cannot read stops only itself. Name the file below the list and sheet, offer
`Show file` and use the form's explanation when a field is invalid. An offline Saved sheets line offers Connect
to sync; first-sheet-read help keeps Settings inside its Small sentence. Spell levels have counts without an extra Spells heading. Cantrips omit Prepared. Coins sit below Equipment & coins. Party
and encounter rosters use the run's Bloodied heart, word and colour. Closed Technical details uses plain words
for rules not yet read or supported.

## Recording and processing

Keep the party bar below the Session page. Measure the header with both Record and the live
clock, microphone detail and Stop. Reserve the larger number of lines so starting or stopping
leaves the note in place. With Lookup closed, use compact controls when that puts
both states on one line. Beside Lookup, keep full labels while dragging the splitter
unless a group cannot fit on its own line. A warning can use more lines.
Keep the actions menu in the column under its button, clear of the scroll bar.
If a column cannot hold the menu, use the nearest column that can.
Allow one line for the name of another session. Switching play can remove that name as
recording starts. Shorten a long name with an ellipsis. Show the full name on hover
and when Stop has the keyboard. Keep the microphone detail separate.
Record opens a popover over the page without moving the draft. Name the session and microphone,
using the same microphone name as Settings. Show Ctrl+Shift+R to stop. Remind the DM to tell the table and explain that audio
stays local until Process. Where the recorder supports it, Change input opens the Settings chooser.
Returning to Session shows consent again with the saved choice. It never starts capture. Put the folder
path on its own line with `Copy recording folder`. Offer `Not now` first. Escape closes the popover.
Give `Start recording` keyboard focus unless there is a choice of sessions. From another session,
name both sessions and offer `Record active session` and `Switch and record`. During combat,
offer `Pause fight` in place of the switch. Use the normal save and sync checks. After the
pause, wait for the explicit switch. After an automatic stop, Record again asks for consent.
A successful restart leaves the old stop reason in the file’s history and ends the retry.
When no recorder or input is available, give the reason on Record and offer `Recording settings`
in the header. Show the count as `1 recording` or `2 recordings` beside the date.
Ctrl+Shift+R stops the recorder from any page without moving focus. Stop signals the recorder
and waits in the background. Show Stopping until the child exits and the file is checked.
A queued restart says Restarting and offers Cancel restart. The shortcut also cancels a restart.
While recording, rail status stays visible everywhere and time counts
audio saved, stopping when saving stops. The rail label, hover and link follow the same file.
Prefer the live microphone to a background job. Open the list and reveal the file. Use
Recording, Recording silence or Not saving audio consistently on rail and session. Silence has warning colour
everywhere after a minute, including the run notice, and no banner. On the session page, only the icon and
status word use warning colour; detail stays Small and muted. The header names the session by Stop even when the DM reads a different session.
Do not repeat the clock in a lower banner. The stall banner says `The recording of “<session>” stopped saving audio. The first <time> are kept.
Record again starts a new file.` If the input is unavailable, give the reason and offer Choose an input
in place of Record again. Keep Stop available. Rail silence omits time. Start the hover and accessible
description with the recorded session, even in silence or when the Timeline files an event elsewhere.

On Session, show the live status, elapsed time and microphone detail once beside Stop recording
in the header. During silence, put the time in the detail (`Silent for over a minute · 2:14:05 recorded`).
`Check the input in Settings` gives the input chooser the keyboard.
Mark the live file with the status icon. Omit its size and Process. Show KB for a finished clip
under 1 MB, rounding up. Show Record again on a stalled row. A stall uses the banner when its row
is hidden. If the session folder or the live WAV is missing, offer Stop without Record again.
When Splat cannot verify the recording, tell the DM to check the Recordings folder for moved
or hidden WAV files. Keep this alert visible across pages. Showing another recording does
not dismiss it. A recorder can keep writing after a move to another session. If the live file
is missing, block Process and Delete on recordings until Stop. A row
offering Record again owns recording in that view and omits its repeated session name. Failed, Stopped and
Cancelled stay in the session list until retry or dismissal. Cancellation uses the warning icon
and colour. Keep each stop/failure reason and last job step beside status, even after banner
dismissal. Hide stored reasons while live or processing. Explain the reason under the status in plain
words, such as `Reason: the microphone is no longer connected.` Row and banner hover keep the recorder’s own words
(`The recorder said: no such device.`). Unknown errors keep the recorder's words in the sentence. Cancellation names the stopped part and offers
Continue processing.

For a saved clip that stopped automatically, show **Stopped by itself** in a neutral tone.
Use the error tone for missing audio or failed processing. A background job on another clip does not
block recording. Only the current stop or stall offers Record again. Missing inputs put Choose an input first, before
Record again and Process, in row and banner. Banners and rows share the recovery sentence. Visible recording
rows own failures, stops and stalls; other pages use a bottom banner that does not move Next turn. Automatic
stops offer Open the session. Banner choices are secondary, except the one primary; the banner's dismiss is the
close icon at the message end, named `Dismiss this error`. Failures stay in the banner and rail
until dismissed or retried.
After a successful audio deletion, clear only that recording's processing failure. Record again is
primary when it can start. Unresolved recording recovery takes priority over processing: Choose an
input when the input is missing, otherwise Record again. A blocked action never owns primary. Audio removed
stays visible in results after WAV deletion. Mark surviving results `Files kept` with a warning.
The delete dialog names the session and clip once. List the audio and results found at confirmation,
including the first pass, review and warning. Explain permanent deletion where there is no Trash.
If Splat cannot list recordings, name the folder and offer Retry. Keep visible any clips it could list.
Lead the deletion result with files kept or missing and the count removed. `Show files` gives
the complete report. A recording row's sentences (stop, failure, cancel and result
warnings) keep READER_MEASURE; its rule, menu and events keep LIST_MEASURE; result readers
keep READER_MEASURE for prose and its rules. The session list keeps the date on line two during recording, jobs or a processed result, with the state
after it (`2026-11-01 · Processed`). Each row is two lines high, the title over line two, and both end in an
ellipsis when the row is narrow; the row's hover and accessible name hold them whole. Line two holds the
date, then a twin's file name, the recording state and `Playing` or `Takes new events` where applicable,
separated by ` · `. In a narrow column, show the destination alone if only the date would share
its line. Equal titles and dates show each file name on line two and in its accessible
name. The rail says Processing cancelled. The list keeps Cancelled.
The rail keeps `Recording saved` for up to eight seconds. A campaign switch or removal of that
WAV ends it early. Deleting a different clip leaves it alone.

### Processing and results

Use a busy icon and one Processing progress line. Give the pass and elapsed time in seconds,
minutes or hours. Omit the stream’s character count. Quiet `Cancel` has its own line under it, at the progress words'
left edge, so a stage's longer words never move it. Rail and session list say Processing; hover keeps the full step.
Errors and setup help call the chosen text service the transcript and summary service, as in Settings.
Not processed uses a neutral file icon. Continue processing resumes stopped or failed work. Process and
Continue processing are primary when no other primary action is in view.
Only the first available recording owns that primary action. Later rows use secondary actions.
Give live recording faults first priority, then the open session’s available clip.
Keep a failure in another session visible with a named action such as `Retry Session 1`. A blocked
banner action does not take primary from an enabled row. A blocked banner `Continue processing` says why under
the alert, as every locked choice does (the bottom banner above). With the audio removed, the banner drops the
failure's advice to process again, so the words and the blocked control agree.
While recording consent is open, Start recording owns primary.
Keep the clip time with the action and reveal them together on keyboard focus. Group the speech
and text destinations on separate lines. Show what each available Process or Continue processing action sends and where, in muted Small
text at reader measure below that action. Repeat the disclosure even when two files send the same
data. Use the same words for the visible notice and the action’s accessible description.
Keep the notice clear of tooltips. Include any non-default port in
the service address. Say processing can take several minutes and the DM can keep working.
For Process and retries, name the raw transcript, any saved unchecked first pass and the recorded
session’s details sent to the text service. Name the source of the notes. Preview notes and events
shows the current draft for the selected session or the saved file for another session, with the
same events and exclusion of Secrets and clues as processing. Check the session ID in the saved
file each time the DM previews or processes it. If the file is missing, unreadable or belongs to
another session, name the file, keep Retry available and send nothing.
With a complete transcript, say audio is not sent
again. Skip the speech service checks and key lookup for this job.
With a partial transcript, name the remaining audio parts, starting with the first unsent part.
With no transcript, describe sending the full audio. When the speech model accepts a prompt, disclose
the session and campaign names and up to 500 characters of earlier text sent with each part.
For a missing key, use the same service name and Settings link in the banner and row, including for Process again.
Carry the purpose, provider and address with the link. Give the matching key field the keyboard.
If the draft uses a different service, keep it and focus the service choice. Explain the difference
before offering a key field.

The retry banner shows the destination and data for its own recording. Include the clip time and
number in the banner and the action’s accessible name. Say `the recorded session’s
name, notes and events` in processing disclosures because another session can be open. Check the file, current
service settings and any job in progress for every processing action, including Process again.
Open in Session leaves any reader and reveals the alert’s clip. A retry can process a different
finished clip during recording while the live file is in place. Keep the failure reason and give
the next step for the current blocker. When a summary exists, a retry opens the replacement decision
before sending anything. On Process or Continue processing, check that
the service and audio still match what the DM saw. If either changes, show the new details and
wait for another press. Before either service receives anything, check the raw transcript against
the WAV parts. If counts are invalid, disagree or would change which parts are sent, stop, say
nothing was sent and explain how to recover.

Align the row menu with the right edge. For a finished WAV, Open audio uses the system player.
Show in folder reveals it or opens its last folder if it moved. Both stay available during processing.
Delete waits until processing ends. Keep `Process again…` above `Delete…`. Require the complete raw transcript.
If it is missing or incomplete, explain how to restore it. Recheck on confirmation and never
send audio to replace results. Process again starts from the raw transcript. Name that transcript,
the session details and the service in the confirmation.
Show secondary `Not now` and red `Replace the results`. `Keep the recording` is secondary. Processing help keeps
READER_MEASURE; the Process again message sits in a scope capped at it, with Not now and Replace the results
together below. Clean and warned results say Processed in the rail until a later recording or processing replaces the result.
Opening the session acknowledges the completion notice and keeps the result and its warning. On that
session's own Recordings panel the row says Processed, so the `is processed` banner does not show there, and
that view counts as reading it. Warnings retain icon and colour. The
session list shows the warning icon and Processed in warning colour before any session state.
A clean result shows the check icon and Processed in the success colour, as on the recording row.
For a warning, the recording row, list hover and accessible name use `Processed, with a warning`.
On the Timeline is a success link for added events and transcript markers. Marker text takes
its content width, capped at READER_MEASURE. A marker's Add
result (`<event> added to <session>.` with `Undo add <event>`), from the list or the marked transcript, is in the session
pane's message footer, newest first among its results. Leaving Recordings closes that view of the result.
Timeline keeps the event's Undo. The row keeps On the Timeline. One action column
sits an L gap after it, or below the facts if space is tight. Add and On the Timeline align left in that column.
Row rules span only the combined width. Show the placement below On the Timeline after Add. Let long placements wrap.
If the Timeline file cannot be read, block Add in both the list and the transcript and link to the error.

A marker’s time opens its own line at the top of the text, as far as the scroll permits. The line shows Add
or On the Timeline after its words. Show the time, place and duration there. Match the original suggestion
by session, recording, time, title, kind, place and duration. Editing or moving the event keeps its link.
If the source changed, the line says “The recording changed.” and offers
no Add. On a first switch between transcripts, match the nearest time. Returning to an unchanged
view restores its part, marker and scroll position. A separate reading starts at its own place.
An empty or unreadable file shows its name and Retry. Only a nonempty summary offers Add to notes
or shows In notes.

The viewer uses compact prose from the first frame so a jump to a marker stays in place.
The back link, muted date, Open audio for a finished WAV and Add to notes on
Summary sit above the view choices. Put part number, count and time in one picker between
Earlier part and Later part arrows. Use one segmented control for Summary, Final transcript,
What the check changed, First pass (unchecked) and Raw transcript.
Find (Ctrl+F) searches the open text across parts. Enter and Shift+Enter move between matches.
Go to match opens the part at the passage and shows the matching marker’s action. Escape restores
the previous part, marker and scroll position. When tight, replace the view choices with one dropdown naming the current view.
The Small automatic draft notice scrolls with the text. The row
states an empty check once: in the warning line, or, while processing again hides that line, as `The check
returned nothing` beside Raw transcript. Never both. Keep `L` between the row's actions and the events heading.

## Settings

The account column ends with `About Splat` and `Splat 0.1.0` (the version), then `Keys` (F1),
`Report a problem` and `Copy system details`. Align the controls at the top, and reserve one
line for the result. `Report a problem` opens the
project’s issue page in the browser and preserves the clipboard. Only `Copy system details`
puts the version and system on the clipboard. Its button says `Copied` for two seconds.
Keep the issue link available. Splat sends nothing itself.

Use Campaigns and D&D Beyond account group headings in both layouts. With at least 1016 px of
available page width, give each group its own pane. Split the width equally up to `FORM_WIDTH` plus the
scroll lane for Campaigns. The account gets the remaining space after an `XL` gap. Below that
breakpoint stack the groups, campaigns first. Keep this order during a run. State the lock reason below `Campaigns`. Keep the campaign count in the
list heading and the page header context empty. Put Reload from disk last in the page header on
Campaigns and account. With no campaigns, hide Reload from disk unless
settings need repair. Account help and trust text keep `READER_MEASURE`.

At either width an idle account shows `Not connected`, a quiet `Connect…` and help explaining
that sign-in is optional. `Connect…` opens the form below the status and focuses the masked
cookie field. While the form is open, the same button says `Cancel`, even after typing or a failure.
It closes the form and help and clears the pasted value. Keep the status
line one control high. Preserve the value, caret and open help when the layout changes.
Show pending requests, errors and warnings with their actions. Show connected account controls directly.
Keep the optional sign-in explanation visible after a failed attempt so Connect stays in place.
A failed Connect says `Connect failed` with the error icon and colour, on the page and in the rail; `Not connected`
is only the quiet idle state. Its cause sits in Connect's reason slot, `S` left of Connect, where the DM pressed; it
wraps there and never moves Connect. While the cookie field is empty, the slot says `Paste your sign-in cookie
first.` instead.
Explain the cookie and the storage choice above the field. Leave Remember off on first use.
When a sign-in expires, keep its Remember choice for the retry. Use an unchanged saved cookie
without writing it again. Ask before replacing or removing a saved sign-in, including after a
cancelled restore. Enter and Connect ask the same question.
Enter submits a filled cookie field. While connecting, keep the disabled form in place with Cancel at
its right edge. Cancel during automatic or manual sign-in leaves saved sign-ins alone.
Keep Disconnect available when an earlier sign-in may remain. Connect is primary
when it can act, even if Add campaign can also act. A failed save offers Connect again. A failed removal warns
that an earlier account may return and offers Retry removal while the temporary account stays connected.
Put quiet Disconnect beside the account status. Ask before disconnecting. Focus
`Keep the connection` while connected or `Keep the sign-in` for a saved sign-in alone. Show
`Disconnecting…` while removal runs. Settings and rail share an account-status function.
If Disconnect fails to remove the saved sign-in, show `Could not remove saved sign-in` with the reason
and `Try again`. Retry the removal without asking for a new cookie.
Rail shortens Signed out of D&D Beyond to Signed out, retaining full hover text. Not connected is the ordinary
state for local play. The rail, Party and Settings say `Not connected` or `Connected`.
In the rail, hover and the accessible description name D&D Beyond and explain that
Splat works without it. Wrap Connected · not
remembered on two lines with full hover and accessible text. Settings states recovery once.

Campaigns share one action column within `FORM_WIDTH`. Repeat the switcher’s folder labels for
duplicate names. When no campaign exists, each page that needs one shows its own local Add form.
Keep the form width steady as the folder preview appears. Offer Connect to D&D Beyond…
beside Open the Library when disconnected. Keep a pending import separate.
Propose a folder in Documents for the first campaign and beside it for later campaigns.
Follow changes to the name until the DM chooses a folder or edits the path. Keep that choice on restart.
For a typed path, offer `Check folder` even with a blank name. Browse starts the same background
check after a choice. Typing and recovery never start a scan. Show folder errors and allow another check
after repair. Check again before writing. Keep the name from the file read-only while opening a campaign.
Keep the typed name for a new folder or copy.
Back and Forward revisit setup even before campaign data can load. Show only available
shortcuts in Keys. Until a campaign is open, Notes takes the DM to Session to add or choose one.
At first launch, focus Campaign name and explain that a name creates a campaign and Browse opens one.
Mark the open campaign `Current`. Other rows offer `Open`.
With existing campaigns and none open, `Open a campaign` opens the switcher on the current page.

Use one layout for Add, import and Edit details. Put the action row above the full-width
Campaign name and Folder rows. Keep Browse… beside Folder. On Add or import, put Cancel
at the left, the reason or proposed folder beside it and Add campaign at the right.
Campaign add forms close on success. On first launch
offer Clear after any input. Undo clear restores both fields and any live suggestion until
the next edit or submission. It creates no folder. For an existing campaign, show the name in `Campaign.md` and offer
to open it. Keep `Will create` in view and shorten only the start of a long folder path.
When an import would link an existing folder, name both campaigns and offer `Open and link`.
Show the result and Undo on Link and folder. For a copy, explain which folder will change, the
new heading and IDs, the updated references and the removal of the link before registration.
Keep `Add as a new campaign` available while the DM types the name. Check the folder
again on that press. A different path ends the offer. For an existing campaign, enable
Open campaign even with the name field empty. Edit details focuses and reveals the name field. Keep `Add campaign` available when `Add from D&D Beyond` is collapsed.
The command opens the local form and focuses Name. Keep any unfinished import.
If a remote row disappears, return to local Add. The drafts menu names each import and
offers review, Copy and Discard with Undo while its remote campaign is unavailable.
Only a matching remote ID can resume an import.
In the stacked layout, when signed out with existing campaigns, follow
the open add form with `To import from D&D Beyond, connect your account first.` At first launch
the account's own invitation follows the form, so omit the extra hint.
Keep name and folder edits separately for each campaign, even when Add, import or another campaign
uses the form. Keep the rail marker while any registered campaign has edits. To resume, even after a restart, choose `Resume details…` for that campaign in
Settings → Campaigns and account. Restore only the changed fields over the latest saved details. Save and
Discard clear only that campaign's edits. Ask for the existing Campaign.md folder when moving
a campaign. A folder error ends with its form. Global read errors stay visible.
The edit form uses a save row with Cancel or Discard at the left and Save details at the right.
An unchanged form blocks Save details with `No changes to save.`
One key rule for both forms, in Settings and on Link and folder: Enter in either add field presses the displayed action.
Ctrl+S presses the Save of the one form on screen that owns it, and only that Save shows the
key. In Settings, **Save details** can take the key while the form is open on
**Campaigns and account**. The account controls leave campaign edits pending.
On Campaign, follow the [Link and folder](#link-and-folder) rule.
Details hides Edit details. Above the fields, put state and Discard at the left and Save details
at the right. Discard restores saved details with Undo discard. Clean forms use Cancel. In the wide layout
each pane keeps its own footer, `S` below its content, so a result stands under the
column that owns it. Show each details draft's Undo when its form is open, until the next edit
or a change to its saved name or folder. Each registered copy keeps its own `Undo add campaign`.
Opening or adding another campaign preserves both results. Apply the list's switch lock to registration
Undo. When the added campaign is open, offer `New session` or `Continue session` alongside
`Build an encounter`. When a session cannot open directly, offer `Open Session`.
`Remove from Splat` acts immediately and leaves
`Removed <name>. Folder kept.` with `Undo remove <name>` (locked as Undo add campaign is), one
result for each removed campaign. Show the reason only while Undo is locked.
Adding that campaign again ends its removal result.
Changing or closing the active campaign ends its Added or Opened message. On return, show the
shortcuts with a neutral label. Keep copy and removal Undo. Removing the open campaign opens
the first campaign left and names it in the result until the next switch. Undo opens
the removed one again while that campaign is still open. Undo puts back only the registration and writes no campaign
file or folder: while the settings file holds the bytes the removal wrote, it gets its earlier bytes back; after
Splat's own later saves, only that campaign's entry goes back in. A settings file changed outside Splat, and a
folder or `Campaign.md` that is gone, refuse with the reason, and the Undo stays. The campaign link's result is not
here: it belongs to Link and folder. The account's footer holds restore and worker errors. One column's result never moves the
other column. In the stacked layout, show each group’s results directly under that group. Campaign → Link and folder has the same footer for the details form and the link's result. The D&D Beyond list's
action column starts `L` after the widest remote name. Linked rows name the local campaign and
offer Open, with the switcher’s lock when it would change campaigns. The current row offers
`Link and folder`. Use the list labels for the local link status and the Link to action. The picker names the same destination. While the open campaign has no link, each row
not yet added also offers `Link to <campaign>` before Add…: it links the open campaign and opens Link and folder,
where the link's result `Campaign link saved.` stands with `Undo link campaign`. Undo puts the campaign's earlier
link back while the campaign still has the one saved; otherwise it refuses with the reason. The link goes to the
campaign open at the press, and only while that campaign still has no link. Import opens below its
chosen row with a new sibling folder filled in. Keep the campaign name in its field and omit a repeated
heading and the open row’s Add action. Distinguish duplicate remote names with the DM’s name or,
when that does not distinguish them, the campaign ID. Show the same labels in the link picker. Reload from disk names the local reload
action. A settings write that could not confirm the folder change offers `Retry save`. Check the
saved settings first, then retry only the folder sync.

In Settings, the campaign list checks archive dates in the background on entry, on reload,
when registrations change and after a clean-up. Keep the link status on one fixed-height line.
Give the full link name on hover. Beside it, show a muted folder icon, the count older than
90 days and a quiet `Clean up…`. If none qualify, try 30 days and then 7 days.
Keep the last counts for the same folders while scanning. The button opens the dialog at the age shown.
Only when there is no count, offer `Clean up archives…` in the row menu. It opens at 90 days.
Check the folder on open and when the DM changes the age (7, 30, 90 or 365 days).
Keep the dialog, age selector and `Keep the archives` in place across reads. Reserve space for a
full page of files and the delete action. Hide the old list and delete action while checking.
Name the campaign and full folder and show the count for the selected age.
When it is zero, suggest an age with matches when one exists.
Show more files as the window grows taller. For long lists put quiet Previous and Next actions beside the count. Show the
page number after both buttons and reserve space for a full page on the last page. Show read
errors first. Group the filenames under their relative folder, repeating the folder at the
start of a new page. Keep the warning close to the delete action. Give the number going to
the Trash or being deleted for good across all pages. When both apply, mark each file with
its destination. `Keep the archives` has the keyboard. With no matches there is no delete action.
Put the next useful age and its Show action directly below the summary.
Until Close or Escape, show the number moved to Trash, the number deleted for good and any faults.

### Recording services

Keep the save row (`Save settings` and `Discard`) above the privacy reminder and the scroll area,
with `XS` above and between them. Align Save with the widest service and instructions layout.
A hairline separates them from Recording. Align the form and footer with Campaigns.
Scan for inputs on entry. Offer `Refresh` beside Recording and put input help under its chooser.
A missing recorder gets an explanation under Recording. `Check input` listens locally for two
seconds on the selected input without saving settings or audio. Distinguish equal descriptions by device
name. Keep the check across a refresh while that input and recorder remain available.
Changing the input ends its result.
If the installed recorder cannot use the saved microphone, block recording and any restart.
Keep the input chooser available so the DM can choose System default and save that choice.
When saved settings lack a required address or model, link to the first missing field beside the
privacy reminder. Leave `S` clear on the right for the page scrollbar. Opening instructions or
Saved keys brings the opening lines into view once.
Remember the address and model of each service while switching choices in an edit. Keep keys separate.
Pair Speech service with Transcript and summary. Align the pair with the header. Each column is
340–560 px wide. Stack each pair in the same order when both columns and an `XL` gap no longer
fit. Use group headings for Recording and the services. Use muted Small labels for Service,
Address, Model and API key. Mark the key optional for a local service and omit prompts for an empty
optional key. Keep the masked field at full column width. Put `Remove key` beside the saved status
and name the service in its accessible label. Confirm with `Keep the key` as the safe choice.
Show the OpenAI speech
model example only for OpenAI. Input and Service are `Dropdown`s. Accessible
names keep service context. An Input opened from elsewhere (a session's Choose input) takes the focus, and the pane's focus arbiter brings it into view with its field and the Recording heading above it (`pane::reveal_with_focus`), with no scroll of its own. Speech setup first explains how to turn
recording into text. API compatibility help sits beside custom services; Codex limits appear only when
selected. Combat sync help uses muted Small text. Help on this tab keeps READER_MEASURE, as Account help does,
and says what a choice does, not how it works (`It cannot change your campaign files.`). The second service
keeps one name: `Transcript and summary instructions`, `Transcript and summary API key`, and accessible names
`Transcript and summary service`, `… address` and `… model`. The custom service's help is the Service field's
own help. A value that blocks processing says so below its own field (`Enter the address.`, `Enter the model’s
name.`), `XS` below the field and before the field's own help; the field part then keeps `L` before the next
label, as after any help. A key for another service says why it is not sent; the key's reason and the footer
say what to do. The speech key is needed only to transcribe audio. The tab's notices (a missing key, a
settings file that cannot be read or saved, and `A new input applies to the next recording.`
while one runs) sit in its message footer, `S` below the fields, so the form never moves when one comes or
goes. Instructions span both service columns below the form, or use a third column when it fits.
Let each editor grow with the window height. Keep `Use Splat’s own instructions` in place and
block it while the default is in use. Reset leaves `First pass instructions are Splat’s own again.` (or Second) with its Undo,
one for each instruction. The settings file is replaced only while it holds the bytes Splat last read or wrote: a
file changed outside Splat keeps its words, Splat reads it again and says the change was not saved, and an Undo
refused that way, or by a failed write, stays. When the DM chooses a service that leaves such a field empty, that reason scrolls into view, once; a key
problem keeps its reason at the key row, so the view stays. A saved key says `Saved on this computer.`;
`keyring` stays in warnings about the keyring itself.

The masked key field spans the service column. The line below it describes the pasted key first, then
the saved key, and stays when empty. Leave an optional field quiet until the DM types. A paste alone
enables Save and Discard. Enter in a filled key field, `Save settings` and Ctrl+S use the same
checks and ask before replacing an existing key. Name each key, provider and address in the
confirmation. `Keep the key` or `Keep the saved keys` keeps the whole form. When one part fails,
say which settings and keys were saved and which still need attention.

Store each purpose, provider and service address with its own key in the desktop keyring. Verify all three
before sending the key. Copy an older bound key to its own entry before converting the old entry to a service
list. Never infer a key's owner from the settings file. Offer to remove an older key with no verifiable owner.
Show inactive keys with their purpose, service and address in `Saved keys`. Never show the secrets.
Offer removal once per key, below the current key's state or in the list. Name the purpose and service in each accessible
action. Confirm removal with the service and key name. Give `Keep the key` the keyboard first.

Before changing a service or address with a pasted key, ask to discard that paste.
Focus `Keep the key`. Only confirmation clears that input and its edit history. Ask before Discard drops pasted keys.
Focus `Keep the changes` in that question.
Discard leaves saved and temporary keys alone. Undo cannot restore a paste. While a save or removal is
pending, show which action is in progress.
If a save fails, the new key lasts until Splat closes and an older key may still be saved. If removal
fails, offer a retry. Removing a temporary key leaves any older saved key alone. If Splat cannot
check a key, offer Check again. Warn before closing with an unsaved key or an operation in progress.
Name each unsaved key's purpose and service. Keep editing reveals the key and offers retry or removal
even after the DM has switched services.

### Touchpad

The Settings header's `App preferences` action opens and reveals Touchpad.
On Campaigns and account, put a Touchpad section under About Splat. Keep the sample available while
the section is open so the DM can move the pointer from the control to the sample.
Scrolling speed is a dropdown with 1×, 2×, 4×, 8× and 12×,
default 4×, with Small help `Applies at once. Try it as you scroll. Mouse wheels keep their speed.`: the one
setting that does not wait for a Save ([How settings apply](#how-settings-apply)). Save it with the computer in
ui-state.json, not with the campaign. Include numbered rows in a short scroll area to try each speed.

## Icons

Icons are Phosphor Regular (MIT), from the bundled font (`assets/fonts/Phosphor-Regular.ttf`).
`.gitignore` forbids committed images, so icons are glyphs or drawn shapes. All icons come from
`gui::icons`, which names only glyphs in use (`icons::RUN`, `icons::WARN`, …); `icons::phosphor::*` holds
the raw glyphs. The code points live in `design::icons` (which `gui::icons` re-exports), so a state
method names its icon from there; to add a glyph, look up its code point in the font and add a constant
with the glyph's Phosphor name in its doc line. Never pass raw
symbols as widget text (the lint's `raw-symbol` rule). Icons support words; replace words only for universal
meanings, with accessible names and tooltips. `PIN` marks an effect with a time: the dock's `Effect`, a row's
count of effects and the notice line's reminders.

## Tests

- `design::tokens::tests` checks WCAG contrast over token pairs. A `gui::theme` test keeps the GPUI values
  equal to the tokens.
- `design::lint` reads every Rust file of the app, `src/gui/` included, and the campaign, character, content
  and execution crates. It fails on raw colours and type sizes outside `src/design/`
  (`raw-colour`, `raw-size`), raw icon text (`raw-symbol`), a straight apostrophe inside a word of a UI string
  (`straight-apostrophe`), a phrase, fact, HP fraction or sheet label written outside its owner
  (`phrase-owner`, `fact-owner`, `hp-fraction-owner`, `sheet-label-owner`), a control whose label is only an
  arrow (`arrow-label`), an alias of a `clippy.toml` ban (`banned-alias`), a suppression of a ban (`ban-allow`, counted for
  each file; `ban-allow-wide`, on a file, a module, an `impl` or a trait, never allowed), a call of an old
  kept-results entry point (`old-undo-path`), and a raw file write by its
  spelling (`raw-write`: `fs::write(`, `fs::rename(`, `File::create`, `OpenOptions`, `.persist(`, a `libc`, `rustix`
  or `nix` rename, link or unlink, `set_len(`, and an import that hides one), whatever `allow` stands over it. Only
  the files of `file_batch` and the writers outside every campaign folder have a `raw-write` count. The shrink-only allowlist is
  `src/design/lint_allowlist.txt`: a count above it fails, and a count below it asks you to lower it.
- `design::results::STAGED` counts the calls that a part replaces (`Outcome::Refused(`, an Undo with no
  object, a `Ctrl+S` binding outside the root, …) for each file. The counts can only go down
  (`design::results::tests::staged_calls_only_shrink`).
- `clippy.toml` lists the paths that a design part replaces (an order made by hand, unchecked sentences
  and words). `check` runs Clippy with `-D warnings`, so a new call outside
  its owner fails. A function that still calls one carries its own
  `#[allow(clippy::disallowed_methods, reason = "...")]` on the innermost function, and the design lint
  counts each file's (`ban-allow`): a new one fails until its count is raised on purpose. In a function that
  writes files, the allow stands on the one statement that calls the banned path, not on the function.
- `clippy.toml` also bans the raw file writes (`std::fs::write`, `remove_file`, `rename`, `File::create`,
  `OpenOptions::open`, `tempfile`'s `persist`, …). A write or remove of a file in a campaign folder goes
  through `splat_campaign::file_batch` (with the bytes Splat read; a WAV header's lengths through
  `file_batch::wav`), or through its short list of files that hold no person's words
  (`file_batch::owned`). The bans list the `libc`, `rustix` and `nix` calls that rename, link, unlink,
  open or cut a file too. A function that writes outside a campaign folder
  (the config and cache folders, Cargo's `OUT_DIR`) allows the ban with its reason. A test module that
  writes fixtures and outside changes allows it once, as the first line inside `mod tests`.
- The GUI tests (`devenv shell -- gui-test`, [Development](development.md#gui-tests)) drive each page
  through the harness and write captures. The [kit gallery](development.md#kit-gallery) shows controls and complete layouts. No
  test compares the captures: look at each capture that a change can affect, at each size it is taken.
- An app control or text over a scroll bar or a column splitter is an app fault, because the press there
  belongs to the bar or splitter. Fix the clearance; no review may accept it.
