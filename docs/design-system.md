# Splat design system

The [product brief](ux-intent.md) describes what the DM needs. This document sets the rules for
layout and interaction. `src/gui/` draws the theme and the kit. `src/design/` holds the tokens, the plain data
(results, the save state) and the lint ([Widgets](#widgets)). Tokens are the only source of colour, size and
type. A lint test (`src/design/lint.rs`) keeps other code from adding raw values.

## Art direction: a working ledger, at night

A DM keeps a ledger for hours in a dim room. The screen must feel like a well-set page and a confident tool.
It is not a dashboard, and it is not parchment.

- **Warm dark, one theme.** `theme::install` sets `ThemeMode::Dark`. All neutrals lean warm (hue about 35°).
  The page is `#1B1815`, not black. Text is paper `#E9E1D3`, not white. There are no large bright areas.
- **One accent: blue-black ink, inverted (`#A9BDE6`).** Most state colours are warm or earthy (HP damage,
  warnings, conflicts). Temporary HP and concentration are cool, and they are told apart from the accent by
  shape and word. The party's side mark is a warm neutral, so that it is not read as the accent. The accent
  marks the current thing, the primary action, focus, and a link in running text. It is not decoration.
- **Three looks for words that act.** In running text a link is blue with a line. In a list, a table, a head
  or a side panel the name of an object is plain text, and its line shows on hover and on focus. This also
  holds in a table of a note. Words that
  say a move (`Open Settings`, `Show file`) are plain text with a quiet line. A number or dice that roll
  have a dotted line in `rule` below them (`Look::dots`). Where each number of a column rolls, they have no
  mark at rest. The fill comes under the pointer and with the keyboard.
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
  Reserve space for a side pane and its gutter only while the pane is visible.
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
| Hack (`family::MONO`) | Library editor, code in notes and templates | Source text only. `Type::Mono` |

`text_right()` right-aligns a number. HP and initiative hold their place because the font's digits
have one width. Do not paint digits in fixed cells.

**Fallback.** Every UI family falls back to Source Serif 4 for symbols such as `× – — ½ ¼ ¾ ⅓ ⅔`, then
Phosphor. One owner gives them: `theme::font` is the only code that makes a `gpui::Font`. Every text
style comes from it: `TypeExt::ty` and `icon_font` set a role's whole font (`Type::font`, `Type::icons`),
so an element at any root (the window, a hover tip, a drag preview) has them, and a font that code makes
to measure or to draw runs is `Type::font`, so measured words shape as drawn words do. A theme unit test
checks every role's font in its order; the design lint finds a font made by hand anywhere else
(`.font_family(`, a `Font` or `TextStyle` literal, `gpui::font`, empty fallbacks:
`font-by-hand`).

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
| `NumeralLarge` | UI Bold 18 / 22 | Current turn or lost HP at the run’s scale, XP and D&D Beyond roll totals |
| `Round` | UI Bold 18 / 22 | The round number in the run header |
| `Prose` | Serif 16 / 24 | Rules text at full width |
| `ProseCompact` | Serif 15 / 22 | Rules text in a narrow column, a card or a recording |
| `ProseStrong` / `ProseItalic` | As prose | Named actions, emphasis |
| `StatLabel` / `Stat` | SmText 13 / 18 | Stat block rows |
| `Mono` | Hack 13 / 18 | Markdown source |

**Measure.** Lists of rows with actions use `LIST_MEASURE` (880 px), so actions stay near the names.
The encounter and group editors fill their panes and keep row actions beside the facts.
`READER_MEASURE` is 488 px at `Prose`, about 62 characters on average and at most 75 (T6.1). Read-only entries
keep this measure.
`NOTE_MEASURE` is 640 px, about 85 characters. The words of a note keep it on every page, to read and to write.
Tables and pictures in a note can take the width of the pane. Editable Library source and World file repairs fill
the space left by their neighbours. Every reader starts at the pane’s left edge. In Library, long prose can fill
two reading columns with an `XL` gap. Break at a section or paragraph and keep the columns in
reading order in one scroll area. Stack them when two full measures no longer fit. Keep the
scroll bar next to the last column. The [previous session beside a draft](#preparing-a-session)
uses its resizable column for text. In Library and World, a short table's rules stay within the
reading measure. Give a wide table its natural width up to the pane’s visible right edge.
Lookup and other side readers keep their tables at their own width.

**Prose size.** `kit::Markdown` reads in `ProseCompact` in a column narrower than `READER_MEASURE - 60` and in
`Prose` otherwise. The column keeps the scroll bar's lane whether the bar shows or not. If the bar chose the
size, a column near the step would change size and bar on every frame. `Markdown::compact()` is always
`ProseCompact`. A DM screen tile is `Prose`. When the tile is wider than `LIST_MEASURE`, `kit::ProseSize::Large`
makes the words and the headings larger by `PROSE_LARGE` (18 / 27 for `Prose`), and the lines get the same number
of letters. The words have this size to read, to write and in Arrange.

**The run has its own scale.** `RunScale` holds a row height and type sizes. The roster (`Plan::new`) takes the
largest of `ROOMY` whose rows all fit with no scrolling. Else the height of a row chooses between the two smaller
ones. The [Party tile](#party-tile) takes the same scale and has two smaller sizes for a small tile.

| Scale | Row | Name | HP / max | AC, initiative | Conditions | Roster width |
|---|---|---|---|---|---|---|
| `RUN_COMPACT` | 38 | 16 | 20 / 13 | 15 | 14 | 560 |
| `RUN_REGULAR` | 52 | 18 | 24 / 15 | 16 | 15 | 640 |
| `RUN_LARGE` | 68 | 22 | 30 / 18 | 19 | 16 | 760 |
| `PARTY_SMALL` | 32 | 12 | 14 / 12 | 12 | 12 | |
| `PARTY_TIGHT` | 26 | 12 | 14 / 12 | 12 | 12 | |

## Colour tokens

`design::colors()` returns the active `Colors`. Names say what a colour means. Each family below maps to
section 6 of the brief. **Colour is never the only signal:** each state also has a word, an icon, or a shape,
and the tests in `src/design/tokens.rs` and `src/gui/theme.rs` check contrast. Use at least 4.5:1 for text,
including selected text, and 3:1 for large text and controls.

| Family | Tokens | Words and shapes that go with them |
|---|---|---|
| Surface | `page rail raised well hover raised_hover selected selected_mark current_row` | Recessed, raised, sunken; `selected_mark` is the bar at a selected row's start; `raised_hover` is a hovered row on the raised surface (a menu's item, a picker's row, a dialog's row). The kit part that draws the layer chooses it |
| Search | `found` | A solid ground and an underline for a passage or a match. A match over a passage has a heavier underline with short ends. The current match has an extra edge above the words |
| Text marks | `highlight selection` | A solid ground for `==words==` and a translucent fill behind selected words. A thin line marks each end except where the caret stands |
| Line | `hairline rule field_border` | Decorative rules, and the 3:1 field edge |
| Text | `text muted faint disabled` | Primary, secondary, tertiary |
| Stat block | `stat_heading` | Warm gold for character sheet and live stat block headings. Size and spacing identify each section. |
| Accent | `accent accent_fill accent_hover on_accent focus` | Focus also has a 2 px ring |
| Destructive | `destructive` | The verb of the act that loses something |
| Recording | `recording` | `Recording` with its time and a record icon, in the rail on every page |
| Turn | `turn.current turn.next` | The word `Turn` and a bar; the word `Next` |
| HP | `hp.healthy damaged bloodied zero temp unknown track` | Damaged HP uses the text colour and a part-filled bar; other numbers are tinted by state, with a bar under them, `Bloodied`, a neutral mark with `0 HP` (a skull would be a verdict, and death is the DM's ruling), `+5 temp` and a strip above the bar (a shield is AC), `?` |
| Participant | `participant.absent concentrating condition changed` | `Absent`, `Concentrating` (`Conc.` in a narrow row), each condition by name, a neutral muted pencil and `Changed` |
| Side | `side.party enemies other` | The side name, with a square, a diamond or a circle. No red and green |
| Sync | `sync.off first_read matching pending conflict read_only error` | Icon and word in every case |
| Connection | `connection.connected offline busy` | Icon and word |
| Document | `document.clean unsaved saved invalid external read_only` | Icon and word |
| Result | `result.error warning success info` | `message` adds an icon, and a bar where it is not a success |
| Roll | `roll.best` | The die of a natural 20 and its `Crit`. A natural 1 has the muted colour of `Miss` |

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
keys also scroll. The thumb is 4 px wide at rest and fills the lane under the pointer.
Tab steps over it. No app control or text lies over a scroll bar or a splitter: the press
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

The statuses stand at the foot of the rail, above Lookup. Pin the live microphone status above the
notices that scroll. While recording in a window shorter than 800 px, use compact page buttons
without gaps. Restore full button height at 800 px. Restore the gaps when the window has
another 24 px (`MIN_TARGET`) for the package review link. Keep the buttons in place when
the link appears. Keep room for a whole scrolling notice even when the microphone is silent,
a package needs review and **Recent actions** is available. Keep both links in view.
Keep Lookup, Trackers, Notes, Settings and the account line at the bottom of the rail.
A DM with no D&D Beyond account has no account line. While a fight syncs its sheets, the line is there and says
`Not connected`.
Use the account’s second line for progress so that Connected stays on one line.
Keep Ctrl+K, Ctrl+T and Ctrl+J visible in all states. Mark the open panel with the selected
fill and an accent bar. A muted bar and pencil identify waiting Notes under Lookup or Trackers.
Ctrl+J and the rail resume the selection in waiting Notes. When Lookup moves to a tile, Notes comes back
beside the grid unless a log there takes the words. Opening a draft that uses the whole page closes both
panels, including waiting Notes. Before a campaign opens, the rail
and F1 explain that Ctrl+J leads to campaign setup. Trackers points to the visible form first.
On Session, the Notes hint identifies the current session or explains what to do first. Ctrl+Alt+1 through Ctrl+Alt+8 follow
the page order. Ctrl+, opens Settings. Choosing a page in the rail by click, Enter or Space
works like its shortcut. A successful switch of campaign in the rail also gives the page the keyboard.
Return to the last control still on that page. On a first visit, start
at the open row in the list, the document in reading mode, the first tile or the selected tab.
Session opens for words: the caret stands [in its note](#notes-and-templates), and only a field or a
control of its canvas gets the keyboard back. After **Prep** only the note or an open form has it, and after
**End play** only the note.
When a fault replaces the page content, the home is the action of the fault that changes no file.
Clicking empty space keeps the keyboard in place. The fight’s command area takes the
fight keys. With Notes open, choosing a page still gives that page the keyboard. Click the
empty page area to leave the current field and send words and Ctrl+S to the note. An input
method keeps the keyboard while it composes text.

A disclosure keeps the keyboard. Close a menu, panel or form to go back to the opener.
If a link opened Lookup, Ctrl+K to search inside it keeps the same return to that link as F6.
In a form, Escape clears a filled search or closes a picker first. Escape again leaves the form
from any control.
Keep the caret and scroll position. Give a new object the keyboard. On removal, use the
next row, then the previous one, then the main control of the empty list. Bring a row
outside the view back into view.

A command key acts once per press, even when the first action moves the keyboard. Release the key
before the next action. This applies to Enter, Delete and Space on controls, fight commands,
quick action digits and the Notes and Trackers shortcuts. Holding Ctrl+J or Ctrl+T keeps the new
panel state until the key comes up. Typing and arrow keys can repeat.

Ctrl+N presses the main act of the page. In a page header, that is the framed button: `Add package…`
on Packages, `Add campaign…` in Settings. One act of a page has the key (`kit::new_key`). Its hint shows
the key and F1 names the act. When the act is blocked, the key moves the keyboard to its button, which
shows the reason. On Timeline the page and F1 say the reason. A page without a main act has no Ctrl+N. On Session, World, Library, Party and
Encounters, and on the DM screen before play, the key opens the New form. In Templates it opens the menu of **New template**. In Groups it starts a group.
In an open encounter or group it starts the next one, and unsaved words wait as a draft.
In World it starts a note, as `Note…` in the `New` menu does, and on a canvas it adds one. On Timeline it
opens the menu of event kinds. Ctrl+E switches between reading and editing in the open Library entry. Keep a
built-in entry read-only. These page shortcuts leave side panels and open menus or dialogs alone.

Keys that a DM knows from a browser or from Obsidian do the nearest act: Ctrl+P and Ctrl+O search in Lookup,
Ctrl+W closes the side panel that shows, F5 reads the files again and says so, and Ctrl+/ shows the keys. F2
renames the row with the ring in a list, else the open World note, Library entry, session or DM screen grid.
Ctrl+digit stays with the DM screen and the fight. A status starts with a capital on every page, whatever the
file holds.

`Keys` (F1) sits beside Settings. The panel opens at the top with the keyboard in `Find a key`.
Its words match a key, what the key does or the name of a group, and each group shows the keys that match.
With no words, show `Everyday keys`, `Go to a page` and the page’s own keys. The other groups stay closed
until the DM opens one. When a note had the keyboard, `In a note` is open before the page’s own keys. Put New under its page heading
and show each list key once. At the default window size there is room for two columns.
Balance the groups without splitting any group. The arrows, Page Up and Page Down scroll the panel while
the keyboard is in the filter. Tab reaches `Report a problem` and `Copy system details` at the end.
Enter and Space act only on a focused, visible control: a key that scrolls the panel takes the keyboard from
a button, and the next Tab starts at the filter. The key of a page closes the panel and goes there.
Escape clears a filled filter first. Then Escape closes the panel, as F1 and a press outside do. Distinguish a Lookup panel from a tile, text Undo from the last action, and
local drafts from work that needs a decision on close. In tables, Tab and Shift+Tab move between
cells and Enter moves down.

Reserve two `Small` lines below Settings for the account: `D&D Beyond`, and under it the state, which
leads to **Campaigns and account**. When no account was ever connected, the two lines stay empty, because
Splat works without one and Settings and Party offer it. So the account never moves Lookup, Trackers, Notes or Settings. Rail statuses (recording, processing, unsaved words,
sync) share one area just above Lookup, which scrolls when they do not fit. Show faults first, then waiting
work, then information. Keep the page items and the lower controls fixed. Line up status icons
and words with the icons and names of the pages. Underline links that go straight to one item. Use a caret for a choice of
destinations and an information button for details. A failed connection opens the account and its reason. Tab order follows
reading order. Show `Trackers not read` in the status area only when the ledger, the manifest or
a house rule note in play cannot be read. Otherwise show the Due count in
the warning colour at the right of `Trackers`, before its key, while notices are due. The bell and the word
stay where they are. In a narrow rail the key gives way to the count, and the hint still has it. Use `99+` for a larger count and give the full count in the
hint. The count is a separate button, `First due notice`. Press it to show the first notice.
The Trackers label opens or closes the panel, as Ctrl+T does, even when a notice is due.

**One place answers a roll.** Outside a fight, the answer stands in one line at the foot of the pane that
has the pressed number or action (`Pane`, `roll_link::answer`): the entry and the roll, the total, then the
dice (`Adult Black Dragon · Rend  19 to hit  d20 8 + 11`). A sheet, the Library, Lookup, the World and a
pinned tile use the same line. It stays until the next roll, `Hide roll`, or another page or campaign. A
pane shows no line before its first roll. Tab brings a number into view with room for one answer below
it, so Enter can roll it again in place. If the answer wraps, keep the focused control in view. A pointer
press does not scroll the pane. An action that rolls nothing has no control. An action, a
tile and the rail repeat no answer. An attack with a natural 20 or a natural 1 has its die before the total.
Only the participant’s Run controls write to the fight’s Log.

**A roll does not look like a link.** Words that roll have the colour of the text over a dotted line, in rules
text and in a stat block. The columns of a sheet and of a stat block have no mark at rest, because each number
there rolls. Words that open something are blue and underlined. Say `Roll`.

No rail target moves when a fight opens, pauses or ends. `DM screen` comes first and `Encounters` second.
Encounters stays selected in the list, builder, initiative setup, live fight and results. From a fight,
the rail item and `View encounters` both open the ledger and leave the fight open. A draft that needs attention stays open.
The strip on other pages keeps the fight one press away. Find paused fights under In progress.

## Widgets

The code has two halves:

- **Drawing.** `src/gui/theme.rs` and the kit (`src/gui/kit/`, one file for each part). Pages build every
  control from the kit. The kit wraps gpui-component in Splat's tokens; pages never call gpui-component
  directly.
- **Plain data.** `src/design/` holds what does not draw: the tokens, the results of acts and their Undo
  (`design::acts`), the state of a draft (`design::save`), the per-change cache (`design::memo`), the number
  and count formatters, and the design lint. A page builds the data, and a kit part draws it.

### Choose a kit part

Read the part's doc comment and its callers. See
[the kit](#the-kit) for every part and the [gallery](development.md#kit-gallery) for working examples.

| Task | Shared behaviour | Page decision |
| --- | --- | --- |
| Act once per press | [`key_table::once`](../src/gui/kit/key_table.rs) keeps a command key down in this window until release. The window guards Ctrl+J, Ctrl+T, Enter and, outside text, Delete and Space | Call it for a letter or digit that acts. In an Enter binding, call `key_table::submitted` when it takes a command. Leave typing and movement alone |
| Open a page or a panel from the rail | [`NavItem`](../src/gui/kit/nav.rs) shows the selected page, a panel’s shortcut or a waiting panel | Use `compact()` for the page buttons while recording in a short window |
| Respond to a key or button | [`on_act`, `clicked` and `on_edit`](../src/gui/kit/mod.rs) update the view and request a frame. `on_window_act` gives the handler the window and context | What changes and, for `on_window_act`, when to request a frame |
| Offer a first step in an empty pane | [Empty state](../src/gui/kit/empty.rs) fits each action to its label and gives forms the available width up to the reading measure | Supply the purpose, first action or form and any alternatives |
| Say what an act did, with its Undo | [`kit::acts`](../src/gui/kit/acts.rs) keeps refusals in the pane, labels the earlier result after a failed Undo and sends completed actions to the [window](../src/gui/kit/results.rs). A long action label fits its pane. Use `Acts::offer_pair` when both names must stay visible. Only a short result can move into the header. Offer a free column with `results::prefer_column` even if it ends above the page foot. Use `spare_below` below a short reader and `tile` to leave room for older results above low tiles. Use `follow_row` when a new row has to clear its own result. Mark fixed controls with `keep_tools_clear` and scrolling content with `keep_clear`. Keep the steps of parked drafts in keyboard order. A menu or picker lies over that result | Give `refusal_copies` a label and value for each item the DM needs to copy for a repair. Register checked changes with `Acts::swap` and the store in `kit::undo_key`. Give each swap a `Redo` choice. Keep the full text when Undo removes the only copy of the DM’s words. A button and the key move the same step. Check which record the DM can see. Let the pane report its own refusal once and scroll to it on a keyboard retry. See [Messages and results](#messages-and-results) |
| Save a draft | [`SaveBar`](../src/gui/kit/acts.rs) draws the state, Discard or Cancel, and Save | Fill a `design::Save`. Use `reason_line` for a reason in a fixed header. The window can show a short result in that space when it is empty. For an empty line in another fixed header, use `kit::results::spare_line`. See [The save row](#the-save-row) |
| Set a yes or no choice | [`Checkbox` and `Switch`](../src/gui/kit/checkbox.rs) wrap the words inside the press target | Supply the label, state and action. Use a switch when the change takes effect at once |
| Name the file an action changes | [`button::file_choice`](../src/gui/kit/button.rs) wraps the full path beside a short button and puts its effect below | Give the button a distinct accessible name and supply the path and effect |
| Offer choices after a message | [`Message::action`](../src/gui/kit/message.rs) puts safe choices first and starts each new line at the message text, including a quiet button after a framed one | Supply the actions and say which one loses work. Use `Message::copy_named_draft` to tell drafts apart by their spoken names. For failed Redos, `kit::acts::redo_copy` names Copy text from its row |
| Resolve a changed file | [`Message::draft_choices`](../src/gui/kit/message.rs) orders the actions and asks before a write that has no Undo. For a moved file, `DraftRisk::WriteTo` names the new path again. Use `Message::confirm_replace` for the same question when the other choice saves a copy. [`DraftComparison`](../src/gui/kit/comparison.rs) aligns changed lines, scrolls to the selected group and copies either side. Use the default for a Markdown body, `note_file` for a complete note and `plain` for settings. Use `file_first` for Encounters | Supply the draft and the disk text, the risk of each choice and the checked writes |
| Ask before an action without Undo | [`MenuButton::confirm`](../src/gui/kit/menu.rs) opens with Cancel selected. In a message use [`Message::confirm_action`](../src/gui/kit/message.rs) | Supply the button and the menu item that explains the effect and performs the action |
| Choose where to start or continue | [`pane_step::home`, `home_action` and `request`](../src/gui/kit/pane_step.rs) give a new control priority over a return, then use the page’s first choice | Give the page’s focus handle, its action to focus an editor, or the unique ID of a new control for this draw. Use [`Button::always_show_focus`](../src/gui/kit/button.rs) when the DM needs to see which button has the keyboard after a click |
| Return from a form or panel | [`pane_step`](../src/gui/kit/pane_step.rs) keeps the controls that had the keyboard in this window. When a form or panel closes, its visible opener gets the keyboard back. A field keeps its selection across a layout change. Keep a deliberate move to another control. If a press opens a field while the DM is writing in that pane, give the keyboard back to the text. The close prompt, the find bar and three parts of the DM screen (the place picker, the search for a new tile and Ctrl+J in the log) store the control that had the keyboard and give it back themselves. The image viewer and an opened spell give it back to their own picture or spell | Do nothing when the form goes away. Call `pane_step::leave(page, window, cx)` for an Escape that leaves a control that stays, such as a field. A part that must give the keyboard back itself stores `pane_step::holder(window, cx)`, never `window.focused(cx)`. Give `pane_step::form` the action for Escape after the inner control has finished. Give `pane_step::held_form` to the page's `Header::held` for a draft left behind. When the link is short, it shows the draft name first. Use `held_row` in a list or a panel |
| Show a shortcut on focus | [`Button::key_slot`](../src/gui/kit/button.rs) keeps the label and suffix in place. `key_when` centres the label while the key is hidden | Use a fixed slot for repeated quick actions |
| Keep an act from a stray Enter | [`Button::no_return`](../src/gui/kit/button.rs) is for a button that acts again on each press: it ends a turn or a fight, or takes a rest. The keyboard never comes back to it by itself, also not from a menu, the find bar or the close prompt | Add it to each such button: no check finds one without it. Leave it out where a next Enter is meant (quick actions, the steps of a tracker, **Undo** in a fight) |
| Keep a double click to one control | The window does it: the later presses of a double click act only on the control that took the first press, not on one that came to its place. Quick presses on one control (**Next turn**, a stepper) each act | When the id is a place in a list and the act takes its line out, name the line with [`Button::of_line`](../src/gui/kit/button.rs), also on a `Checkbox`. [`kit::once`](../src/gui/kit/mod.rs) makes a double click one act where the button stays and a second act is not meant: a rest, an add button of the Timeline |
| Give a short effect beside a button label | [`Button::suffix`](../src/gui/kit/button.rs) shows the amount in small muted type, separate from the shortcut | Give the full effect in the hint |
| Keep values below a heading visible | [`Button::hint_above`](../src/gui/kit/button.rs) puts the keyboard hint above the button when it fits. This leaves the pointer hint unchanged | Use this on tile tab controls and the Rest party button above the players |
| Keep nearby rows visible | [`Button::hint_beside_pane`](../src/gui/kit/button.rs) puts the keyboard hint outside the pane when there is room on either side. The pointer hint stays by the button | Use this for tracker actions, History and the tracker menu |
| Keep a warning below a button visible | [`Button::warning_below`](../src/gui/kit/button.rs) puts the hint above the button on hover and keyboard focus | Use this for Undo and Redo on fight results. `MenuButton::in_field` does this for a field with a warning |
| Change a value where the DM reads it | [`Button::value`](../src/gui/kit/button.rs) shows words in the text colour and opens a field or a menu in their place. [`Picker::on_value`](../src/gui/kit/picker.rs) keeps a wrapping link and opens the choices under it from `IconButton::link_caret` | Draw the field at the height of the value, and close it when the keyboard leaves |
| Find and edit a passage | The editor reserves space above Find. [`FindBar`](../src/gui/kit/find.rs) owns the query, options, match marks, navigation, Edit match and Replace. When a roll changes, the active field takes the keyboard back. Replace ignores an Enter meant for that roll or a preview. Both replacement buttons wait for a match. Both fields let the input method finish first. The kit distinguishes each match from the passage below it and keeps the marks visible through a selection. [`Pane::reads`](../src/gui/kit/panes.rs) names the document when the reader takes the keyboard. `panes::on_read` reports when the DM uses a preview | The title of the open document, which documents share the same `FindHandle`, when text is appended and when a preview counts as a visit |
| Show copy confirmation | [`Button::copied`](../src/gui/kit/button.rs) reserves both labels and keeps the action name. [`Copied`](../src/gui/kit/copied.rs) writes the text or the file and times the confirmation | Supply the owner and the text or file |
| Adjust column width | [`EdgeColumn`](../src/gui/kit/edge.rs) and [`ListDetail`](../src/gui/kit/panes.rs) support drag, arrows, Home and double-click. They keep the automatic width until the edge moves | Supply a column, its natural width and its range |
| Switch pages with tabs or a picker | [Tabs](../src/gui/kit/tabs.rs) keeps Ctrl+Tab and Ctrl+Shift+Tab in the same scope with either control | Give the row its choices, current index and action. Use `on_rename` for names the DM can change and `menus` for all actions of a tab |
| Keep actions beside a selection | [Floating bar](../src/gui/kit/menu.rs) has the same frame as a popup and keeps pane and tab keys active | Place the bar and supply its actions |
| Offer choices from a button, a status or an icon | [`MenuButton`](../src/gui/kit/menu.rs) shows a scroll bar for a long list and brings the focused choice into view. Escape returns to the button without clearing the search around it | Give stable keys, labels and any identifying details. Use `Button::fit` for a name that can be long. Use `MenuButton::more_labeled` to show a short status beside the dots. Use `menu::row_shortcuts` for a row with its own controls. Use `menu::open_item` to link to one choice |
| Open a menu at a point | [`LayerMenu::at`](../src/gui/kit/menu.rs) fits the menu inside the window | Supply a point relative to the parent and the actions |
| Compare an object with a list | [`layer::keep_clear`](../src/gui/kit/layer.rs) moves the open list to the closest free side of the object when it fits | Put the marker inside the object and give it the menu or picker ID |
| Show matches beside a search on the page | [`Hosted::suggestions`](../src/gui/kit/picker.rs) for picker rows or [`layer::suggestions`](../src/gui/kit/layer.rs) for a list with its own commands. The list yields to menus and dialogs | Supply the search or its group as the focus owner. Keep the words and selected row while the list is hidden |
| Drag an object | [`drag::source`](../src/gui/kit/drag.rs) shows a chip. `drag::in_place` leaves the moving object visible on its own | Choose the payload and draw the object where it will land |
| Tell equal names apart | [`text::file_hint`](../src/gui/kit/text.rs) keeps the differences across the group and fits whole facts beside them. Hover gives the whole line. Use `text::file_choice` beside other choices | Supply a `FileClue` from the complete group of namesakes, any other detail and an optional name beside it |
| Add a result from a list | [`Button::row_add`](../src/gui/kit/button.rs) keeps a quiet plus and Add visible on every row | Name the target and handle the press |
| Check that a whole control is visible | [`kit::fully_visible`](../src/gui/kit/mod.rs) checks all four edges against the current view, including at fractional display scales | Measure the part that must be visible during prepaint. A `Button` clips its contents separately so its own border never cuts its focus ring |
| Restore a visible control | [`focus::restore_if_visible`](../src/gui/kit/focus.rs) gives a Tab stop the keyboard only when the whole control is in view | Set the fallback focus and request the stop for one frame |
| Jump by letters | [`focus::type_ahead`](../src/gui/kit/focus.rs) goes to the row that starts with the letters typed within a second (`pr` for Prone), or whose name after its kind does (`ash` for `Package · Ashen Marches`). One letter again and again cycles through its rows. A choice, a move or another list starts a new word. It consumes unmatched letters and digits | Supply each row’s words and focus handle |
| Record a physical roll | [`field::roll`](../src/gui/kit/field.rs) names the field and `field::roll_label` changes Roll to Use roll when filled | Supply the table or check, range, typed result and press |
| Group controls | [`group_heading`](../src/gui/kit/text.rs) keeps the title in sentence case and sets its count in muted text | Title, count and position |
| Group a character’s stats | [`text::stat_heading`](../src/gui/kit/text.rs) draws a gold serif heading | Section title and any actions beside it |
| Show supporting facts | [`fact::secondary_line`](../src/gui/kit/fact.rs) wraps a muted fact like a regular fact | Supply a label and values. Use `secondary_summary` for a compact row of labelled facts |
| Put controls in one line of facts | [`fact::dotted_line`](../src/gui/kit/fact.rs) wraps the facts and draws `·` only between two facts of one line. `fact::dotted_facts` also gives each fact its room and shrinks with its row. Use `fact::dotted_after` for a control that grows to fill the line and a fact that can wrap below it | Supply the facts. In `dotted_line` each one ends with `XS` of room |
| Show HP | [`hp::readout`](../src/gui/kit/hp.rs) draws lost HP with more weight, and the current, the maximum and the temporary HP on one baseline. Use `Readout::width` to fit the words beside them. `hp::beside` puts another word on it. `hp::current_type` is the type to measure with | Current and maximum HP |
| Put an action beside a task | [`NoteEditor::task_end`](../src/gui/kit/note_editor/mod.rs) and [`Markdown::written_with_tasks`](../src/gui/kit/markdown/mod.rs) place the action one `S` after short text, also while editing the same words. `DrawnTask::action` keeps the same room before the tick and puts the control in the Tab order after it | Use the task’s words and links to decide which rows have an action. Supply its button and the press or menu for a done task |
| Edit a short preview | [`markdown::card`](../src/gui/kit/markdown/card.rs) fits complete lines and maps a press to the Markdown byte | Supply room after the title, properties and actions and open the editor there |
| Show prose in a DM screen tile | [`TileProse`](../src/gui/kit/markdown/tile.rs) sets the measure, headings and tables. Use [`note_editor::tile`](../src/gui/kit/note_editor/mod.rs) to edit. The reader and editor put a section’s first heading at the same top edge. A task shows its hint on focus and hover. Use `on_task_visible` to identify the checkboxes in view | Supply the note, its actions and the reason when a task must wait |
| Inspect a map or picture | [`markdown::image_preview(id, path, name, PictureForm)`](../src/gui/kit/markdown/viewer.rs) keeps small art at its own size. Use `markdown::framed_image` to fit the picture to a document’s frame. When a first click selects its host, pass `opens: false` until then: the second click of a pair still opens the picture. Both open the same viewer as a Markdown figure. Zoom waits for the picture to load. A read error names the file and tells the DM how to try again. In a fixed frame, hover for these details. Use `picture` for a noninteractive background | A stable id, local file, label and thumbnail size or frame |
| Edit a document | [`NoteEditor::fill`](../src/gui/kit/note_editor/mod.rs) and [`TextEditor::fill`](../src/gui/kit/field.rs) use the page surface with no box and no focus ring, because the text cursor shows the keyboard. While composing, the input method keeps Escape in both editors. Use `TextEditor::inset` for the same text edge as a card with padding `S`. The note editor keeps room below the text for typing without showing a scroll bar for that space alone. Use the note editor for link completion, repair, changes and removal. It tracks the link or embed that each pick inserted for Undo. Its table command shows `/4x3`. Its NPC card shows the save key for the control that has the keyboard. Use `npc_card::source_rows` for table sources and repair links. It loads images in the background and names up to three skipped files per reason. A drop follows the same open Notes or Lookup panel when the page changes. Moving Lookup between a tile and the side panel stops the drop. If the page shows the note’s title, give `Snapshot.header` the start of the text below it. A double click stays on the same word when the title hides. Use `NoteEditor::rows(n)` for a short scrolling field and `NoteEditor::fill_card()` in a movable card. Give `NoteHandle` a hint for a specific task. For a link from a card, give the handle the default place in the draft | Document, source mode and actions |
| Scroll a part of the page and a note as one | [`NoteEditor::above`](../src/gui/kit/note_editor/mod.rs) puts the part over the text and keeps the line that the DM types or reads in place | Supply the part. A row of it that the DM adds asks to be in view with `kit::reveal` |
| Grow a prose field with its form | [`scroll::prose_rows`](../src/gui/kit/scroll.rs) gives the field the spare height after the other controls and the scroll foot | Supply the usual row limit or zero to get the exact number of rows that fit. Count the lines to show. Put the probe on the whole form |
| Preview an object | [`link_card`](../src/gui/kit/link_card.rs) shows the object a link or row opens. A linked attachment has no note card. Its label stays plain even when it names a spell or a roll. A missing canvas still offers a repair | Give an object row its key list and row number. Use `None` where the arrows open the row in the reader, and omit the card for the open result |
| Read a spell | [`spell`](../src/gui/kit/spell.rs) draws the casting facts and the description, including options, tables and upgrades | Supply the casting facts for this creature or sheet. Use `compact` outside a reader. A reader prints the facts as its own rows, and owns navigation and Find |
| Show an attack or spell | [`action_tile`](../src/gui/kit/action_tile.rs) separates the name from each roll and marks the open spell. Every d20 roll has the same mode menu. A roll number names its subject and gives the menu keys separately. Choosing a combat roll takes the keyboard from any text field outside the fight, including a note editor. Escape in the menu gives the keyboard back to the opener. Give the control an id that belongs to the character. When Tab reaches a number, the pane leaves room for the answer | Supply the resolved spell, level and optional roll. Use the same printed occurrence for a title, its shortcut and a save in its rule. Give a compact attack button to `roll_link::button` and the name on the card during combat to `roll_link::fight_heading` |
| Jump to a section or search excerpt | [`note_outline`](../src/gui/kit/note_outline.rs) numbers repeated headings. `NoteHandle::show_passage` reveals and marks the destination, and `show_match` keeps the mark of a passage that a search found. Use [`Markdown::excerpt`](../src/gui/kit/markdown/mod.rs) with an [`Excerpt`](../src/gui/kit/markdown/jump.rs) for a read-only note, `.kept()` after a search | Supply the byte range in the current document and keep each visit with its pane |
| Say that a roll is a natural 20 or a natural 1 | [`d20`](../src/gui/kit/d20.rs) draws the die with its number and turns it for a new roll | Ask `turn` in each frame, and put the die before the words of the roll |
| Show where a change happened | [`motion`](../src/gui/kit/motion.rs) moves, opens or tints for a short time and then costs nothing | Name what changed (`who`), and draw the state as it is now |
| Read a wide table | [`Markdown`](../src/gui/kit/markdown/table.rs) holds the first column and headings in view. The bar follows the visible rows in readers and editors | Give the document a scrolling pane. Both halves of the table share its bottom edge |
| Scroll a passage under a fixed heading | [`scroll_column(…).fit().reading()`](../src/gui/kit/scroll.rs) keeps short text compact and gives long text a visible scroll thumb and the reader’s keys. On a canvas or grid the wheel also works in the gutter before the text | Set the maximum height and supply the heading and text. Leave `XS` clear before the text edge for the focus frame |
| Measure text or an action | [`measure::width`](../src/gui/kit/measure.rs) uses the widest line when text includes a line break. [`Button::width`](../src/gui/kit/button.rs) and [`Link::width`](../src/gui/kit/link.rs) measure the configured control. `measure::wrapped_rows` counts rows at a proposed width | Supply the type and words as drawn, or which actions to show |
| Change a value where the page shows it | [`Value`](../src/gui/kit/value.rs) underlines the value and gives it a press. [`MenuButton::value`](../src/gui/kit/menu.rs) opens its numbers under it | Say what the press does. `Stepper::in_layer` closes the layer on Enter and Escape. When nobody can change the value now, `Value::waits(why)` takes the line away and gives the reason as the hint. Say in the layer who holds the value |
| Edit a required number | [`Stepper::review`](../src/gui/kit/stepper.rs) keeps incomplete input in the same field while the DM corrects it. A click that gives the field the keyboard selects the number | Give the accepted value and any rejected words. Escape restores the value before closing a dialog. Use `on_escape` when the form owns Escape |
| Suggest a completion | [`MenuButton::in_field`](../src/gui/kit/menu.rs) puts a menu of names inside a text field. Use [`Picker::in_field`](../src/gui/kit/picker.rs) for a list that grows with the campaign. The words in the field filter the list. Both leave a warning below the field in view | Which names fit and what a choice writes |
| Edit a name at the head of a page | [`TextField::text_type`](../src/gui/kit/field.rs) gives the type its full line height | The name and type |
| Keep a field clear of a new footer | [`TextField`](../src/gui/kit/field.rs) asks the scroll column to show the whole focused field above the footer and any window notice | Put the form in a scrolling pane |
| Send typing to a field from another control | [`TextField::focus_typed`](../src/gui/kit/field.rs) gives the field focus and lets it undo the edit. The input method keeps Enter while composing | Which keys to send and the new value |
| Put a button or link inside a field | [`TextField::trailing`](../src/gui/kit/field.rs) keeps the control at the end. Enter activates it. Undo and Redo work as in the text until the button opens a menu | The action or suggestions |
| Browse for a folder | [`TextField::with_browse`](../src/gui/kit/field.rs) keeps a quiet Browse beside the field | When to block Browse and how to use the path |
| Check a pasted key or cookie | [`TextField::masked`](../src/gui/kit/field.rs) starts hidden and puts Show and Hide on the next Tab stop. Use Left, Right, Home and End to read a long paste | Name the subject of each button. Supply only the new paste |
| Filter a search in place | [`TextField::search_for`](../src/gui/kit/field.rs) keeps Clear, focus and Undo. An input method takes Escape first. A filled search inside a picker clears before the picker closes. [`FilterBar::search_actions`](../src/gui/kit/creature_filter.rs) adds search commands to the Filter menu and counts the typed filters. Use `with_shortcuts` to put frequent choices on the bar. Use `counts_help` to explain which entries the counts include | Which words to insert or remove and which entries count |
| Choose a safe action for Enter | [`PickerSource::preselect`](../src/gui/kit/picker.rs) can select a match, select Create or wait for a choice. A matching name comes before part of a fixed choice such as No session. Use `suggests` when the rows are suggestions before a word is typed. Use `ranked` to refresh the suggestion after a sync. Use `Answer::Deferred` while the host handles a choice. Use `allow_create` and `create_detail` to control the creation row. Pair `Detail::Path` with `choices_width` to show the destination before Enter and explain when no existing note matches. Use `unusable` to say why a typed name is no choice | Which names are safe to accept, whether creation is available, where it writes, and what has a taken name |
| Put the usual choices before the others | [`PickerSource::second_part`](../src/gui/kit/picker.rs) draws a heading over the second part when both parts have a match. The arrow keys pass over it | Where the second part starts and what its heading says |
| Name the person or object behind a picker | [`Picker::search_heading`](../src/gui/kit/picker.rs) keeps a heading above the search even while the DM types | Give the heading when the picker can hide the name |
| Keep names readable in a narrow picker | [`Picker::stacked_rows`](../src/gui/kit/picker.rs) keeps each name and its facts together. A file and key can show beside the list. In an ordinary picker, Tab into the list to see a cut title and its detail together. Hovering a cut `PathThen` detail shows both the folder and facts. Like `wide_rows`, it fills the free height and shows a cut name in full on hover or with the arrow keys. Both put the hint below the frame of a short list when it fits | Choose the row layout for the available width and supply the facts |
| Show a file and template under a creation action | [`Hosted::stacked`](../src/gui/kit/picker.rs) puts the detail below the name | The path and template |
| Place a search and list in a menu | [`picker::menu`](../src/gui/kit/picker.rs) keeps the search in view, fills the free height and shows the active row’s cut title and details in one hint below the list. `create_as` distinguishes a new name, an existing choice and a blocked name | The header, list and naming rule |
| Complete a search value | [`Hosted`](../src/gui/kit/picker.rs) keeps typing in the field. Tab into the list to hear its active choice | Which values to suggest and how to insert them |
| Give a row commands | [`Keys::commands`](../src/gui/kit/key_list.rs) opens the menu above or below the row and names its button from the row | Supply each object's commands. A measured row grows to show why other commands are blocked. For `Earlier` and `Later`, a blocked key wraps the reason in the right half of the row. One press of Enter acts once, including from search. Use `RowCommand::rename` and `::copy` for file rows |
| Put links inside a row | Use `link::in_row` for a link or `Markdown::in_row()` for links in text | A short preview can set the row’s width. The link gets the press with any modifiers. The wheel scrolls the list |
| Give a row one action for click and Enter | [`Row::bind`](../src/gui/kit/list.rs) puts the list’s one Tab stop on the named row. Tab brings the whole row into view even when none is active. Use `Row::wrap` for a tooltip or drop target. Use `Row::menu_after_content` to keep the menu close to short content on a wide row | What opening the row does |
| Give a row a full description | [`Row::detail`](../src/gui/kit/list.rs) gives the words to speech. If the row cuts them short, it also shows them on hover and on focus of the row itself | The full detail and whether it was cut |
| Keep a short ending beside a name | [`text::suffix_line`](../src/gui/kit/text.rs) keeps one space between the ellipsis and the ending | Supply the name, the ending without a leading space and the full hint. Allow room for the ellipsis and the ending |
| Fit facts on one line | [`text::fact_line`](../src/gui/kit/text.rs) cuts before the separator of a fact that does not fit | Give each fact as one string with its label and value together |
| Keep a search match in a short line | [`text::match_line`](../src/gui/kit/text.rs) fits whole words around the match, omitting the day or kind if necessary and any separator at a cut | Supply the label, the excerpt and the byte range in the excerpt. Keep a required source or destination beside the line |
| Show a title and detail | [`two_line_row` or `list::two_lines`](../src/gui/kit/list.rs) lays out both lines. `list::with_actions` keeps the controls beside the words. In a key list, `Item::custom` leaves both lines clear of the bar | Content, search terms and actions |
| Choose and inspect an entry | [`Keys::open_words` and `toggle_on_space`](../src/gui/kit/key_list.rs) give F1 the row action and the separate Space action. Tab puts both on the same entry | What to tick and what to open |
| Align a pinned save row | [`FormLayout::groups_width`](../src/gui/kit/panes/forms.rs) gives the header and groups the same width | Which form owns the row |
| Keep the top row through a fold or refresh | [`ListPlaces`](../src/gui/kit/list_place.rs) follows the row or its nearest neighbour | Use `measured` with the new keys. For a group that can change its key, use `regrouped_by` with the old and new keys. For rows that keep their keys, call `rebuilt_by` before `keep`. For one fold, splice only the children that appear or disappear |
| Bring a measured row into view | [`virtual_list::reveal`](../src/gui/kit/virtual_list.rs) reaches the row even across children that GPUI has yet to measure | Pass the list and row number. A key list does this for each step and holds the chosen row in place when a reader opens beside it |
| Follow a row during refresh | [`Keys::track_active`](../src/gui/kit/key_list.rs) keeps the scroll position. A heading gives way to the row after it | Give `Keys::new` a `RowIndex` with the key of each row's object, never its place. Name the open object with `start_at` on every draw. Use `suggest` for a ranked default, lazy `RowIds<V>` for large searches and `set_active` to reveal a row. Use `with_reader` for a reader beside the list. Pass the total to `opens_as_it_moves` to navigate beyond a preview |
| Search a `ChoiceList` | [`picker::Indexed`](../src/gui/kit/picker.rs) searches the index and reads visible rows. `Picker::initial_search` resumes a search after creating an object. `Picker::open_search` opens a form’s first choice for typing | Index, revision, exclusions and optional action preview. Use `Detail::Suffix` to keep a distinguishing folder or number visible. For `Detail::FileKey`, give the file, the full key and the positions where keys under the same name differ. Use `PickerSource::no_match_for_create` when the list omits a matching note |
| Choose a World type or parent | [`world_type`](../src/gui/kit/world_type.rs) lists the built-in types, searches campaign types and checks locations | Field or creation action, current choice including any unavailable place, and destination |
| Offer another way to create from the same search | [`create_alternate`](../src/gui/kit/picker.rs) of a `Picker` or a `Hosted` adds a choice after Create. `create_kind` of a `Hosted` adds another type for the typed name | Label and action for the typed words. `alternate_detail` of the source shows where each one leads |
| Keep a hint clear of a control | [`Button::hint`](../src/gui/kit/button.rs) and `Button::blocked` leave the button row clear on hover. Use `button::visual_hint` on a custom control that already supplies its accessible words. [`tooltip::anchored`](../src/gui/kit/tooltip.rs) places and wraps a keyboard hint. At the caret, a choice hint clears the entire picker, including any instructions | The words and when to show them |
| Fill the remaining editor width | [`Pane::note_column`](../src/gui/kit/panes.rs) fills the available space | The pane's padding (`inset`) |

When the shared part almost fits, separate the varying choice from the shared rule.
For example, [`Hosted::wrap_arrows`](../src/gui/kit/picker.rs) lets the slash menu opt into
wrapping. The key list implements the movement. Other pickers keep their usual end stops.

### Theme

`gui::theme` has `colors()` (every token of `design::tokens`, plus `backdrop`), the spaces
`XS S M L XL XXL`, the sizes of controls, columns and measures, `Density`,
`RunScale` and `Type` (20 roles). Set text with `.ty(Type::Body)` and icons with `.icon_font(Type::Body)`
(trait `TypeExt`). Import `TypeFace` for `size_px()` and `line_px()`. `theme::install` loads the fonts and sets
gpui-component's theme from the tokens. The macro `token_sizes!` reads each size by its own name. Only a size
that the tokens do not have (`MARK_WIDTH`, `LINE_GAP`) is a number in the theme: the design lint
(`theme-size`) finds the others.

### Motion and scrolling

- The resting thumb uses `field_border` for at least 3:1 contrast with its track.
  On hover it uses `faint` and grows from 4 to 8 px inside the same lane.
- Tab reaches a tracked reader or dialog body when it overflows. Up and Down move a line.
  Page Up and Page Down move a page less one line. Home and End reach the ends.
  A sideways table has its own stop for Left, Right, Home and End. A field or list inside
  the reader keeps its keys.
- Text cursors do not blink. Motion draws the eye during long sessions, so no scroll that the app makes
  is animated: it lands in one jump. The DM's own wheel and drag scroll as usual.
- The app moves a column by itself only to show what the DM asked for:
  - a control that a key gave the keyboard to
  - a form that the DM opened, once
  - a result that an act wrote (a rolled check, a creature added to a group, a tracker's new notice)
  - the heading or the passage of a link, a search excerpt or a recording marker, at the view's top
  - the row that history, search or another page opened
- `reveal::revealed` and `reveal::reveal` ask for one frame that an element shows. `Align::Least` moves
  the column by the least amount: nothing when the element is whole in view. `Align::Top` puts it at
  the view's top. An element taller than the view shows its top. Each kit scroll around the element
  takes the ask, the inner one first. In one frame the page's own ask wins over the keyboard's.
- A Markdown view jumps with `.jump_in(&handle)`, or with `.lands(&Landing)` for a pane of several
  documents. The jump waits for pictures that have no size yet. A scroll by the DM ends that wait.
- A press never makes the column jump under the pointer: the keyboard's own ask acts only after a key.
- [`motion`](../src/gui/kit/motion.rs) shows where a change happened, or softens a panel or a
  message that comes. Nothing else moves. It has six uses, and another one needs one of these reasons:

  | Use | Motion | Time |
  | --- | --- | --- |
  | A side panel opens | What is in it comes 20 px and goes from 25% to its full strength. Its edge stands, and it closes at once | `Panel`, 130 ms |
  | The turn goes on | The band goes to the next row. In a new round it comes from above the first row | `Quick`, 90 ms |
  | A creature joins a fight | Its row opens, and then its words come | `Move`, 180 ms |
  | HP changes | The bar grows, or the part that was lost stays a moment and draws in. A hit that temporary HP takes whole has no motion | `Move`, 180 ms, or `Loss`, 250 ms |
  | A message comes at the foot of the window | It comes 8 px up and goes from 25% to its full strength. A newer one in its place stands at once, and it closes at once | `Panel`, 130 ms |
  | Splat rolls a natural 20 or a natural 1, where it matters | The outline of the die turns a sixth of a circle to its place. Its number does not turn. Only a new roll turns it, not a ruling or an Undo | `Loss`, 250 ms |

  A soft colour (`Tint`, 650 ms) marks the new row, the HP and the new round. It also marks the row
  of the encounter editor that an add made or counted up. It starts to go at
  once. The turn and the selection keep their own colour.
  - Only the drawing moves. The state changes first, so a key or a click during a motion acts at once.
  - A layout with words gets its last width in the first frame. Move the panel, not the lines.
  - A part at rest asks for no frame. The first frame of a page or a row is at rest.
  - `Less motion` in Settings, or the desktop's own choice on Linux, shows each change at once. Splat
    reads the desktop's choice once, as it starts. The tests show each change at once too, unless one
    calls `allow_motion`.

### The kit

Start with the layout that matches the task. The [interactive kit gallery](development.md#kit-gallery)
shows working controls, and a list with its editor, on sample data.

- Give a page header its values: the name, tabs, a count, a state, quiet acts, one main act and rare
  acts. `kit::Header` draws them in one line and decides what goes into `⋯` when the width changes.
- Use `ListDetail` for one or more lists beside a reader or editor. Each list is an `EdgeColumn` with a
  saved column id, its natural width and limits. The kit owns the splitter, gutters and focus order.
  The detail gets the rest of the width. Use `inset_detail` when the form provides its own inset.
- Use `Pane::new` for a scrolling form and `Pane::editor` for a header above an editor with its own
  scroll. A pane’s ID identifies its F6 stop.
- Use `FormLayout` for groups of fields or settings. The page supplies each group in reading order.
  The kit decides when groups can stand side by side.
- Give a message or dialog each action with `.action(control)`. Use `Button::destructive` for a
  choice that loses data. The kit places it last, keeps the gap when the actions share a line,
  and keeps help with its choice. A dialog gives the keyboard to a safe choice.

The design lint catches direct imports of the underlying widget libraries in pages, hand-built
overflow triggers, copies of the page header rule, empty headings and wrapping rows of buttons, and a
label that a page changes to “Copied” by hand. Keep the layout decision in the kit when a new case needs it.

Ids are `impl Into<ElementId>`, words `impl Into<SharedString>`, and a press is
`Fn(&ClickEvent, &mut Window, &mut App)` unless the row says otherwise (`cx.listener` makes them).

| Part | Call | Use |
| --- | --- | --- |
| Action handler | `on_act(cx, change)`, `clicked(cx, change)`, `on_edit(cx, change)`, `on_window_act(cx, act)` | Use `on_act` for Enter or Escape, `clicked` for a button and `on_edit` for a value. Each requests a frame. Use `on_window_act` to move focus or handle a key that can do nothing. Its handler calls `cx.notify()` when needed |
| Results (`acts`) | `Acts::offer_pair(NamePair, press)`, `acts(id, acts, cx, world, store)`, `acts::guarded(…, Guard { blocked, allow })` | The window shows one timed result in a free header line or over the foot of the page. Mark a free line with `results::spare_line()`. Long results and expanded lists stay at the foot on a press in the editor. The result fits inside the offered column. Undo keeps that column under the pointer when the reader grows. A fixed tool row keeps its gap even if the refusal below it wraps after the pointer moves. On the DM screen leave space to expand above even one low tile. Lists on the page leave room to scroll clear of the result. Check the whole new row again once the result has its height. Lists in a menu or picker use the full height of their layer. Return refusals to the pane. A scrolling pane brings the keyboard refusal into view. The window omits the duplicate notice. A failed Undo gives the reason first, then the earlier result. An offered button can shorten its label to fit. The full words stay in its name and appear on hover. `guarded` checks each Undo. See [Messages and results](#messages-and-results) |
| Save row (`acts`) | `SaveBar::new(id, label, &Save).key(bool).local_draft().steady(bool).on_save(f).on_discard(f).on_cancel(f).reason_line(action)` | The state, Discard or Cancel, and Save. A blank `reason_line` can hold a short result. See [The save row](#the-save-row) |
| Text (`text`) | `text(Type, Hsla, words)`, `body_text(words)`, `secondary_text(words)`, `text::one_line(Type, Hsla, words)`, `text::suffix_line(Type, Hsla, words, suffix, hint)`, `text::match_line(Type, Hsla, label, words, hit)`, `text::fact_line(Type, Hsla, parts)`, `text::lines(Type, Hsla, words, n)`, `text::path_line(Type, Hsla, path)`, `text::file_hint(Hsla, file, detail, name)`, `text::file_choice(Hsla, file, detail, bounds)`, `text::with_strong(words, ranges)`, `text::run_in(name, note, words)`, `text::parted(Type, Hsla, words, parts)`, `marked(Type, Hsla, words, terms)`, `icon(glyph, Type, Hsla)`, `rule()`, `gap(px)` | Words that are cut with `…` give their own hint with the whole words, in a `Button`, a `Link` and a drop-down too. Add none by hand, and put no raw words in a `.truncate()` box. When the row has its own hint, one hint shows with both. During a selection that rests on the words, no hint covers it. `text::still_line` cuts with no hint, for an object that the DM is moving. `lines` cuts the last line with `…`. `suffix_line` cuts the name and keeps a short ending on the same line. `match_line` drops the day or kind if the match and its ellipses need that space. Give each side half the remaining room for whole words. A short side leaves more room for the other. Omit a separate middle dot at either cut while keeping punctuation attached to the match. `fact_line` keeps whole facts. Only the first fact can be cut within its words. `path_line` cuts a path at its start. `file_hint` keeps the filename or a single folder at the end. For a longer path, it shows the path before other details. On either side fit whole fields beside the path, starting with the closest one. Compare the paths once before filtering. When space runs out, omit shared folders first, then shared words. Keep each differing folder and the file name when they fit. Shorten earlier words to letters before shortening the last word. Keep each difference, even when two series use the same years. A short name beside it leaves more room for those folders. Give each visible row to the same `tooltip::ChoiceBounds` for this frame. A cut `file_choice` shows its hint below those rows when it fits, or beside them when there is room. `run_in` starts a text with its strong name, as a book prints a trait. `parted` gives parts of a line their own look. `marked` shows each search term as typed. It also marks each word in a term, because the search finds those words apart: `ferry-man` marks `ferry man` and `ferry` alone. It leaves out a word of one letter and the words of a term with a space. A session row opens at the first word of the search that its title and date do not hold |
| Headings (`text`) | `group_heading(title, count, first)`, `text::group_label(words, count)`, `label(words, count)`, `heading(Type, title, first)`, `ruled_heading(title, first)`, `text::stat_heading(title)` | Use `group_heading` for a group, `group_label` on an existing line and `label` for compact captions and column headings in tracked capitals. `heading` takes the rank: `Section`, `Heading` for a panel or `Display` for an object’s name |
| Measure (`measure`) | `measure::width(window, Type, words)`, `exact_width(window, Type, words)`, `icon_width(window, Type, glyph)`, `digit_width(window, Type)`, `wrapped_rows(widths, gap, room)` | Measure the widest line of text or count rows of controls in display order |
| Button (`button`) | `Button::{primary, secondary, quiet, destructive}(id, label)`, `Button::pair(id, names)`, `Button::value(id, words)`, `Button::row_add(id)`, `Button::primary_when(bool, id, label)`, `Button::history(id, step, name)`, then `.icon(glyph)`, `.icon_after(glyph)`, `.name(words)`, `.hint(words)`, `.hint_above()`, `.hint_beside_pane()`, `.warning_below()`, `.blocked(Option<reason>)`, `.selected(bool)`, `.copied(bool)`, `.key(words)`, `.key_when(words, shown)`, `.key_slot(words, shown)`, `.no_return()`, `.suffix(Option<words>)`, `.reserve_label(words)`, `.fit()`, `.compact()`, `.glyph(icon)`, `.small()`, `.in_line()`, `.full_width()`, `.density(Density)`, `.always_show_focus()`, `.focus_handle(&FocusHandle)`, `.on_click(f)` | One enabled primary per window. A dialog reserves it for its commit. Otherwise it is the first primary that the page draws. Other candidates use a secondary border. A primary's key matches the colour of its words. A framed button keeps its full press target and focus ring at fractional display scales. On hover a hint or blocked reason stays clear of the button row. `button::visual_hint(control, words, focused)` shares hover and focus placement with a control that supplies its own accessible description. `glyph` shows an icon in place of the words where they have no room, and the words stay the name. With `always_show_focus` a button shows its ring whenever it has the keyboard, even after a mouse click. `focus_handle` also does this for a handle supplied by the page. Use `hint_above` on a heading button if its keyboard hint would hide a value below it. Use `hint_beside_pane` to keep adjacent rows clear. The keyboard hint goes to the left of the pane, then the right if needed, then above the button if it fits. Use `warning_below` when a warning under the button needs to stay visible on hover and keyboard focus. A test finds it by its words, its `.name`, or `id:<id>` (`button::element_name`) |
| Action rows (`button`) | `button::line(buttons)`, `flush_line(buttons)`, `inline_line(buttons)`, `file_choice(button, path, help)`, `toolbar(first)`, `flush_toolbar(first)`, `form_actions(cancel, commit)`, `inline_form_actions(cancel, commit)`, `form_with_hint(cancel, hint, commit)`, `create_actions(cancel, create, path)`, `create_or(cancel, create, path, instead)`, `create_untried(cancel, create, (folder, reason))` | The row aligns each target and makes room for its neighbours. Give it the controls themselves. `create_actions` shows the new file's path or the reason that blocks Create. See [Buttons and actions](#buttons-and-actions) |
| Icon button | `IconButton::new(id, glyph, name)`, `IconButton::link_caret(id, name)`, `IconButton::overflow(id, name)`, `IconButton::more(id, subject)`, then the methods of `Button` | `×`, a view toggle, `⋯`; never an action that needs words. A blocked icon shows its reason on hover and keyboard focus, as a text button does. Use `more` for a row’s `⋯` and `overflow` for a named group. Use `link_caret` after a wrapping link. Its target starts at the link’s edge and the caret has the same gap as on a value button. `on_row_hover` shows it only under the pointer. Reserve `IconButton::SIZE` |
| Clipboard (`copied`) | `Copied::write(owner, text, window, cx)`, `Copied::file(owner, path, window, cx)` | Keep the receipt with the object. Show confirmation while `owner()` matches. Keep the file receipt alive after confirmation so other apps can paste the file. Report a failed copy |
| File link (`file`) | `OpenFile::Show(path)`, `OpenFile::Edit(path)` or `OpenFile::Folder(path)`, then `.link(id)`, `.footer_link(id, shown)`, `.named_link(id, shown)` with the path in words before the link, or `.menu_item()`. Use `OpenFile::commands(path)` on a row | Open a file in its usual app or in Obsidian, or a folder in the file manager. The window checks the path when the DM presses the link |
| Link (`link`) | `Link::new(id, words)` for a move to a place or a web address, `Link::object(id, words, to)` for a link to a campaign or Library object; then `.small()`, `.strong()`, `.detail()`, `.wrap()`, `.cut()`, `.ends_with(mark, color)`, `.hint(words)`, `.name(words)`, `.blocked(reason)`, `.on_click(f)` | A move to another place, never an act that changes data. `Link::new` has a quiet line. `Link::object` is a name: its line shows on hover and on focus. Use it with `None` for a name that has no card. `.strong()` sets a name apart from words on its line, and `.detail()` is for words from the object below its name. At least `XL` wide and 24 px high. One line by default. The ring of a link that wraps or is cut ends in its column. A comma or a full stop directly after a link goes in `.ends_with`, inside the ring. `.wrap()` is for words of unknown length: in a row it gives way to the other parts and wraps. `.cut()` gives way and keeps one line, cut with `…`. For `Link::object`, the host finds the destination `to` once; the link then has its card, and Ctrl+click, a middle click or Ctrl+Enter opens the object beside, in Lookup. A link to a place or a web address has no second place to open in |
| Link card (`link_card`) | `Link::object(id, words, to)`; `Row::object(to, list, row, window)` for Lookup results and links in a session outline; every note link in the reader's Markdown (`Markdown::destinations` for a host with its own rule) | See [Link cards](#link-cards) |
| Text field (`field`) | `TextField::new(id, value)`, then `.placeholder(..).name(..).masked(subject).disabled(bool).warning(..).width(px).text_type(Type).focus(bool).focus_selected(bool).focus_typed().trailing(element).clearable(id, name).with_browse(id, configure)` and `.on_change(\|&str, window, cx\|).on_enter(f).on_escape(f).on_blur(f)`; `TextField::search_for(id, words, name, placeholder, cx, \|root, words\| ..)` for a search; `.field(caption, warning, help)` for a field with its caption | One line. When the bottom of a scroll column rises, the focused field stays in view unless the DM has scrolled away. Enter in the input submits the field or chooses a result. Enter on Clear or another control in the field activates that control. Undo and Redo follow the same order as in the input. An open menu keeps those keys away from its trigger’s field. Escape closes that menu and keeps the search words. A masked field puts a named Show button beside a fresh paste. While the paste is visible, Left, Right, Home and End scroll it. While an input method composes text, it takes Enter and Escape before the field or its picker. Two-way sync with your `String`: give the value each frame, take edits in `on_change`. `focus(true)` takes the keyboard with the caret after the words; `focus_selected(true)` takes it with all the words selected (a rename). Use `focus_typed()` when the page sends the first keystroke to the field so Undo can take it back. Give one of these for one frame. `on_escape` stops the press there: the window's Escape does not also run. `text_type(Type::Heading)` or `text_type(Type::Title)` fits the full line of a name that heads its editor. Give each field an id of its own on its page. When the field moves on the same page, the caret and selection follow its unchanged words, even while a panel has the keyboard. When a page reopens, it chooses where typing starts. See [Text fields](#text-fields) |
| Field block (`field`) | `field(caption, Option<help>, Option<error>, control)`, `help(words)` | A caption, its control, the error, the help, then `L`. See [Fields and help](#fields-and-help) |
| Physical roll (`field`) | `field::roll(id, typed, label)`, `field::roll_label(typed, automatic)` | Keep the action beside the field. Enter and Use roll record the typed result. Only an empty field permits a new roll |
| Editor (`field`) | `TextEditor::new(id, value).name(..).rows(n).mono().text_type(Type).fill().inset().read_only(..).focus(bool).caret(at).focus_typed().handle(&EditorHandle).follow_links(from).on_note_link(f).on_change(f)` | Several lines that wrap. The selection follows the same field id and words as in a one-line field. Escape ends composition before the form can close. Choose `fill()` for a document or `inset()` to fill a card with `S` inside its edges. A press anywhere in its frame puts the caret in it. `focus(true)` puts the caret after the last word, or at `caret(Some(byte))`. Its words are `Body` by default and `Mono` with `mono()`. With `follow_links(from)`, Ctrl+click (Cmd on a Mac) follows a link in the words: a note opens beside, in Lookup, and a web link in the browser. A link that names nothing and a dice link do nothing. A plain press only places the caret. `on_note_link(f)` opens a note link the caller's way |
| Editor handle | `EditorHandle::new(window, cx)`, `.words(cx)`, `.show_words(words, window, cx)`, `.caret(cx)`, `.set_caret(byte, cx)`, `.selected(cx)`, `.select(range, cx)`, `.focus(window, cx)`, `.bounds_at(byte, cx)` | An editor state that the page keeps, to read and place the caret and to write at it. `show_words` keeps the field's Undo history. `bounds_at` places a layer at a character |
| Number (`stepper`) | `Stepper::new(id, name, value, range)`, then `.on_enter_or_leave(f)` or `.review(rejected, f)`; `.of(note).well(px).change().signed().beside().blocked(Option<reason>).on_escape(f).in_layer().focus_selected(bool).amounts(bool)`; `stepper::well_for(window, digits)`, `stepper::digits(n)` | A change from the page replaces a valid number. The DM has `Decrease <name>`, a well to type in, `Increase <name>`. A rejected `review` value takes Escape before the dialog. See [Editable numbers](#editable-numbers) |
| Checkbox (`checkbox`) | `Checkbox::new(id, label, checked).mixed(bool).name(words).hint(words).blocked(..).focus_handle(&FocusHandle).on_click(f)`, `Switch::new(id, label, on).blocked(..).on_click(f)` | Yes/no settings. `mixed` draws a dash and reports a mixed state. Plain labels wrap beside the mark and the press target grows with them. A counted filter keeps the count on one line and cuts the label with a hint. A switch shown as a mark alone keeps the words in its hint. A line that cannot be chosen shows its words alone, muted, in `Small`, with no box |
| Tabs (`tabs`) | `Segmented::new(id, options, chosen).small().width(px).on_select(\|&usize, window, cx\|)`, `.fit(room, window)` for tabs that share one line with another control in a narrow list: the row, or a drop-down when `room` is too small, and whether that form fits, `.toggle(IconButton)` for a view toggle after the row, which is the last choice of the drop-down, `tabs::scope(element, row_id)`, `scope_with(element, "Context", row_id)` | Page tabs and small exclusive choices: words with an underline, no pill and no fill. Each segment is as wide as its words in their widest state (`Strong`), and its words start `S` from its left edge, so nothing moves when the choice changes. Tab stops once, on the chosen segment. With `on_rename`, F2 on the chosen tab or a double-click on a tab asks to rename it. With `menus`, a right-click, Shift+F10 or the Menu key opens the menu of the tab. When the choice changes, the keyboard goes to the segment that is chosen now, also when a narrow header draws the row as a drop-down. There, Left and Right choose the segment before or after and wrap. Ctrl+Tab and Ctrl+Shift+Tab step the row of the innermost tabs scope on the keyboard's path: give the narrowest element that holds the row and its page the scope. With the keyboard in no scope, they step the first row of the page, also when a menu or a picker replaces it. If a picker replaces the tabs, use `Segmented::in_menu` or register `tabs::menu_row` by count for a long list. A small exclusive choice gets no scope, because it heads nothing |
| Menu (`menu`) | `MenuButton::confirm(button, item)` asks before an action without Undo. For other menus use `MenuButton::new(id, Button)`, `::more(menu_id, trigger_id, subject)`, `::more_labeled(menu_id, trigger_id, subject, label)`, `::link(id, Link)`, `::status(id, StatusLink)`, then `.heading(words).item(MenuItem).items_when_open(f).match_width().in_field(TextField)`; `MenuItem::new(label)` or `::keyed(id, label)`, then `.icon(..).checked(bool).detail(words).key(words).rule_before().heading_before(words).blocked(Option<reason>).destructive().removal().on_click(f)` | `MenuItem::detail` is one muted `Small` line under the words that says what the choice is, read as part of its name; a blocked reason takes its place. `removal` puts the item last. `items_when_open` makes items from data only while the menu is open. When items need the app, build them when `is_open(window, cx)` is true. With `Button::fit`, the menu button can shorten its label to keep the arrow in view. `match_width` makes the menu at least as wide as its button. Escape closes a menu opened from a search without clearing the search. With a field warning, the button hint goes above the field for both focus and hover. See [Menus, drop-downs and choices](#menus-drop-downs-and-choices) |
| Value (`value`) | `Value::new(id, name, shown)`, then `.on_click(f)` | A value that a press changes. It keeps its look, with a line under its words, and it is at least 24 px high. `name` says what the press does (`Change HP`) |
| Popover (`menu`) | `MenuButton::popover(id, Button, content)`, `MenuButton::details(id, StatusLink, make)`, `MenuButton::value(id, Value, make)` | Content in a raised layer under a button, a status or a value. As it opens, its first Tab stop takes the keyboard. `menu::takes_keyboard(window, cx)` is true once while the layer opens, for a field that takes the keyboard with its text selected (`Stepper::focus_selected`). Down and Up move between its Tab stops and wrap; with no other stop, they scroll it by a line. Page Up, Page Down, Home and End scroll it. A text field and a key list keep their own keys. A press outside closes it, and a field that has the keyboard acts as when the DM leaves it. Escape closes it and gives the keyboard back to its button |
| Drop-down (`menu`) | `Dropdown::keyed(id, name, rows, chosen)`, then `.placeholder(..).blocked(Option<reason>).blocked_choice(key, reason).group_at(n).letters().command(MenuItem).trigger_label(key, label).one_line().small().width(px).density(..).focus(bool).track(&handle).on_select(\|&key, window, cx\|)` | Choose one value from a list that stays small (kinds, sides, a campaign's settings). Use fixed words as keys only for fixed app choices. For data, supply (key, words) pairs: the value, the keyboard and the press follow the key. Give equal package and campaign names distinct folder labels. `letters()` is for a form, where a choice only fills the form: a letter then chooses in the closed menu too. A list that grows with the campaign uses `Picker`. The design lint counts each `Dropdown` whose choices come from data (`dropdown-from-data`): a new one is a reviewed raise that says what its list grows with. `small()` is for the rail's campaign switcher, which takes two lines, and with `one_line()` for the menus that say what a list shows |
| Menu that code opens (`menu`) | `menu::row_shortcuts(row, menu_id)` for right-click and the Menu key, `menu::name_menu(name, menu_id, make, window, cx)` for a name with no button for its menu, or `menu::open_popup(id, window, cx)`. Use `menu::open_item(id, item_key, window, cx)` to focus and reveal one keyed choice. Then draw `LayerMenu::new(id).top(element).item(MenuItem)` or `menu::layer_for(&id, content, window, cx)` while `menu::is_open(&id, window, cx)`; `.at(point)` for a menu at the pointer; `menu::any_open`, `menu::close_open_popup` | A row's right-click menu, or a question after a roll. It has the kit's keys, outside press and Escape. `top` is a line over the choices |
| Search suggestions (`layer`) | `layer::suggestions(focused, width, window, cx)`, then `attach(field, &id, fill)` when available | Fits a raised list above or below its field. A press in the list leaves the keyboard with the search. Keep the field in place when the list hides |
| Raised layer (`menu`, `layer`) | `raised()`; `layer::attach(container, &id, match_width, \|widest, tallest\| element)`, `layer::in_window(menu)`, `layer::column_menu(menu, columns)`, `layer::room_start(px)` / `room_end()` / `layer::keep_clear(menu_id)` | `raised` is the surface of every layer over the page: the fill, the hairline, the corners and the large shadow. Use `menu::floating_bar()` for a toolbar that leaves F6 and Ctrl+Tab active. A layer stays between the sides of its pane; `in_window` lets it use the window. A part that owns a room other than `Pane` and `EdgeColumn` puts `room_start` and `room_end` around its children. Use `keep_clear` on the object to compare with an open list |
| Picker (`picker`) | `Picker::new(id, name, source, cx).chosen(words, Option<key>).focus(bool).open_search(bool).title().on_value(shown, button).in_field(field, filter).search_name(..).search_heading(words).initial_search(words).clear(words).removal(Option<words>).create(verb).create_alternate(label, action).density(..).width(px).choices_width(px).wide_rows(px).stacked_rows(px).blocked(..).on_pick(\|root, Pick<key>, window, cx\| Answer)`; `on_search_pick` also gives the typed words; the source is a `PickerSource<V>` or a `picker::Indexed`; `picker::open(id, window, cx)` opens it from a menu item | Choose one object from a list that can grow with the campaign. With `in_field`, the arrow sits inside the text field and the list starts at the field’s left edge. The field supplies the filter and the list takes the keyboard when it opens. The list announces its active choice, including the fixed last row. A Create row with `Detail::Path` says `No existing note matches.` when the search finds nothing. `PickerSource::no_match_for_create` can name the missing kind when other notes match. With `choices_width`, a long path for the active Create row wraps under the search. `Detail::PathThen` shows the folder and facts together on hover when either is cut. `Detail::Suffix` keeps a folder or number beside a cut name. Cut a long suffix at its start. `Detail::FileKey` shortens the file first. When keys share both ends, keep the part that differs in view. When the title, suffix or detail of an ordinary choice is cut, hover the cut text or Tab into the list for one hint with the full choice. Put that hint to the left of the list when it fits. Use `stacked_rows` to put the facts under the name with `S` before the next name. With `wide_rows` and `stacked_rows`, a cut title has a hint on hover and for the keyboard. Both use the whole row as the anchor. Leave the other choices visible when the hint fits beyond them. Keep an `XS` gap below the popup frame when it fits there. Use `search_heading` when the layer can hide the name of the person or object the choice affects. Use `open_search(true)` as a form opens to show the choice and focus its search. Escape returns to the choice. See [Pickers](#pickers) |
| Choices beside a field (`picker`) | `Hosted::new(id, name, (source, view), create, on_pick, cx)`, then `.stacked()`, `.compact()`, `.wrap_arrows(cx)`, `.create_as(propose)`, `.create_kind(label, action)`, `.create_alternate(..)`, `.set_words(words, cx)`, `.field(name, focus, cx)`, `.list(window, cx)` or `picker::menu(id, trigger, search, header, make)` | The list of a picker without its frame. While typing in a note or a search with suggestions, the active choice shows cut words in full. At the caret, both keyboard and pointer hints use the measured frame of the picker, including the lines below a scrolling list. Use `picker::menu` to put a Hosted list in a menu that fits its column. A keyboard hint takes its own space below the list. Return `Proposal::Create(name)` for the label and action, `Listed` for an exact choice or `Blocked(reason)` to explain why **Create** is missing |
| World type and place (`world_type`) | `world_type::menu_for(id, Action::{Field, Choose, Change, Create}, window, cx, pick)`, `world_type::place(id, Place, index, source, cx, pick)` | The same descriptions in World, Lookup and canvas. `Another type` searches the campaign types and takes a new one. Creation shows the folder and any campaign template. Keep an unavailable parent visible by name until the DM clears or replaces it |
| Entry filter (`creature_filter`) | `FilterBar::new(id, &Filter, \|\| choices, window, cx).entries("spells").facts(..).beside(element).below(element).keeps_room(bool).search_actions(element, count).counts_help(words).on_change(\|&Filter, window, cx\|)`, `FilterBar::menu_id(&id)` | The Filter menu (a submenu for each fact, one row of challenge ratings), a chip for each chosen value, and Clear filters. `FilterBar::with_shortcuts(id, &filter, choices, &[..], window, cx)` moves selected facts from Filter to their own menus with the same choices. `counts_help` puts the scope of the counts above the choices in either menu. `fits(Some(rating))` starts the challenge ratings with `Fits the party`. `choices` runs only while the menu is open and gives an `Arc` the caller keeps. `search_actions` puts a page's search choices in the same menu, and the button counts them with the chosen facts. `beside` puts the page's controls in the line of the button and gives the chips the next line; `below` keeps that line without a chip. `keeps_room(true)` gives the button the room of a count up to 9, so that a filter does not move the controls: ask `FilterBar::room_beside(room, window)` if they still fit. The caller keeps the filter |
| Section (`section`) | `Section::new(id, title, open).blocked(..).warning().on_toggle(\|&bool, window, cx\|).children_when_open(\|window, cx\| ..).child(..)` | A `Strong` title after a caret. With `on_toggle` the caller keeps whether it is open; without it the section keeps that under its id, starting at `open`. `children_when_open` makes a costly body only while it is open. See [Sections](#sections) |
| Quiet section (`section`) | `QuietSection::new(id, title)`, a `Section` | A caret and muted `Small` words, closed at first, that open what most readers skip (Technical details), at a page's end |
| Fold heading (`fold`) | `FoldHeading::new(id, name, open).small().blocked(..).on_toggle(\|&bool, window, cx\|).child(..)` | The heading of a part that a page folds itself. Every fold heading has one height. Left closes it and Right opens it |
| Dialog (`dialog`) | `Dialog::new(id, title).child(..).action(button).lead(button).wide(px).review_height(px).initial_focus(&handle).on_save(f).on_escape(f).present(window, cx)` | Use for modal tasks only. The safe choice comes first and takes keyboard focus. Put the commit next. The kit leaves `L` before a destructive action, last. `lead` is a quiet action at the start of the line that can come and go: the others keep their places. The title and actions stay visible while long content scrolls. Keep platform dialogs native. Tab and Shift+Tab stay inside it. A menu opened in it draws above it |
| Message (`message`) | `Message::new(Tone::{Info, Success, Warning, Error}, words).small().whole(id, words).detail(element).action(control).after(element).dismiss(control)` with `.copy_named(id, label, text)` for a named repair value, `.confirm_action(button, item)` for an action without Undo, or `.copy_draft(id, draft).draft_choices(keep, discard, DraftRisk, choose)` and `.confirm_replace(button, file, replace)` for a changed file | Use `copy_named_draft(id, draft, name)` to give **Copy my draft** the full name of its action. Use `DraftRisk::WriteTo(path)` to repeat a moved file’s destination beside `Replace file`. `whole` gives the fitted words their full name and hover. Actions on the same line start `L` after the message. Each new line starts with a frame or quiet words at the text edge. A destructive menu button stays after the safe choices. `after` is for the reason an action is blocked. See [Messages and results](#messages-and-results) |
| Status (`status`) | `Status::new(glyph, word, color).icon_color(c)`, `status(&Status)`, `searching()`, `reading(words)`, `status_link(id, Status).hint(..).on_click(f)` | Icon, word and colour; `reading` stands for the content of a page or a tile until its read ends; a status link's word is underlined. See [Status, HP and facts](#status-hp-and-facts) |
| HP (`hp`) | `hp::readout(hp, max).temp(value, whole)`, `Readout::width(window)`, `hp::readout_in_slot(hp, max, slot, scale)`, `hp::bar(hp, max, temp, width)`, `hp::word(hp, max)`, `hp::temp(temp, whole)`, `hp::hp_color(HpState)`, `hp::current_color(HpState)`, `hp::current_type(hp, max)`, `hp::emphasize(HpState)` | `readout_in_slot` takes the measured width of the maximum. The run uses the same `emphasize` rule at its own scale. Colour is never the only sign |
| Fact (`fact`) | `fact::fact_line(label, values)`, `fact::secondary_line(label, values)`, `fact::secondary_summary(words)`, `fact::words(label, values)`, `fact::dotted_line(facts)`, `fact::dotted_facts(facts)`, `fact::dotted_after(control, fact)` | `Label: a · b` with a muted label, on its own line. A line can end at a dot, and none starts with one. In a compact summary, keep the first word of each value with its label, each quantity with its unit, and a measure such as `30-ft` in one piece |
| Portrait (`portrait`) | `portrait(Option<&Path>, name, size)` | A round picture, or the name's initial on a quiet disc. It keeps a small copy in memory, so a list can show many |
| Action tile (`action_tile`) | `action_tile::tile(id, Roll)` for an attack on a character’s sheet, `action_tile::spell(id, view, SpellHost::{Sheet(open), Reader}, toggle, rolls, track)`, `spell_heading(name, level)`, `spell_reader(heading, words)`, `Tile::take_keyboard(bool)` | A spell shows its name on up to two lines, then compact facts, with no icon, and its card until the description opens. A press on the name or facts reads it. Each effect has its own `Roll` row. Both targets take Tab, Enter and Space. The open tile has the selected fill and the mark at its left. On a sheet, put `spell_reader` directly below the tiles that opened it. `take_keyboard` gives a tile the keyboard when its text closes. Reserve the accent edge and stronger name for an armed action. A roll’s row says `Roll`, so it has no mark at rest. The hint stands above the tile (`tooltip::above`), so its numbers stay in view. The answer stands at the foot of the pane |
| Roll number (`roll_link`) | `RollNumber::new(id, words, Type, RollLink, Arc<str>).row(label, detail, column).in_column().roller(Option<row>)`, `roll_link::button(button, ask, inspired)`, `roll_link::fight_heading(name, armed, window, cx)` | A number that rolls, over a dotted line. `.in_column()` and no line where each number of the column rolls. It keeps the reader’s Tab stop. Tab makes room in a scrolling pane for the first answer. Enter, Space or a click rolls it through the same request as a Markdown dice link. Right-click or Shift+F10 chooses the d20 mode on a tile, a number, an inline dice link or a compact attack. That menu shows the keys (`Shift+click`, `Ctrl+click`). It closes if the character, roll, last fight action or selected participant changes. An unrelated sheet update leaves the menu open. Choosing a participant’s roll during combat gives the card heading the keyboard if the DM was writing outside the fight. This includes note editors, forms, Search, Find and Replace. A field of the fight or a roll number keeps the keyboard if it had it when the menu opened and is still visible. Escape in the menu returns to the opener. Choosing any other roll or losing the roll gives the keyboard back to a visible search, Find or Replace field. If a combat roll vanishes and no field can take the keyboard, the card heading takes it so Enter cannot deal damage. The accessible name gives the subject, dice and roll. The description gives any row detail and the d20 command. The hint and the description each say `Right-click or press Shift+F10 for advantage or disadvantage.` once for a d20. With `roller` it rolls for that run row, else the foot of its `Pane` says the answer |
| Spell (`spell`) | `spell::compact(id, spell, above, fight)` for a card, combat panel or character sheet, `spell::facts(spell)` for the facts in one run | The labelled facts go above the description, and the classes below them on a muted line. `Concentration` shows only when it is `Yes`. In a fight, school and classes come after the rules. `fight` puts the links in the rules. Label the printed level of an upcast spell just above its description. Apply creature exceptions to the cast and keep the printed spell intact. Keep the imported description and casting facts for a character’s own spell. When only the sheet attack gives its range, use it on the card and in both open sheet views |
| Rows (`list`) | `Row::new(id, name).detail(words, cut).height(px).grows().steady().only_words(bool).menu_after_content().selected(bool).unsaved(bool).bind(&keys, at, view).object(..).drags(..).on_click(f).child(..)`, `two_line_row(id, title, detail, selected)`, `list::two_lines(title, detail)`, `list::with_actions(words, actions)`, `list::title(words, selected, terms)`, `list::detail(words, line)`, `row.wrap(f)`, `list::Item::custom(name, control)`, `list::Item::heading(element)`, `list::control_row(element)`, `selected_look(element)`, `selected_mark()`, `unsaved_mark(id)` | List rows with hover, selection and focus. Choose `only_words` for text the button can cover, or `menu_after_content` to reserve a slot after the last child and any unsaved mark. `detail` gives the row a description for speech. Cut words show on hover and, for a row with its own Tab stop, on keyboard focus. `grows` makes `height` a minimum, for words that wrap. `steady` draws the focus ring inside the edge. `list::detail` draws the sign of a fault before its words. `with_actions` lets the words shrink and keeps the controls whole. `Item::custom` uses `control_row` to leave `S` on each side, even when the bar is hidden |
| Tree lists (`list`) | `TreeRow::Plain`, `TreeRow::Fold(Option<FoldHeading>)`, then `.show(width, depth, row)`, `.compact(row, depth)` or `.inset(depth)`; `tree_heading(title, count, first, fold)` | Use it with `Keys::tree(node, set_open)`. The arrow folds the branch and the name selects the row. Left and Right move between parent and child or fold and expand a branch. Pass the width clear of the scroll bar; the row receives the width left after the indent, arrow and gap. Siblings share one column, leaves included |
| Key list (`key_list`) | `Keys::new(count, page, \|root\| &mut KeyList, \|root\| Rc<RowIndex>, \|root, row, window, cx\| ..)` (the last one returns `false` when the page refused the pressed row), then `.commands(\|root, key\| ..)`, `.open_words(words)`, `.toggle_on_space(words, f)`, `.start_at(id)`, `.with_reader(beside, may_leave)`, `.comparison(focus)`, `pane_step::reader(element)`, `.opens_as_it_moves(total, f)`, `.tree(node, set_open)`, `.menus_on(\|id\| bool)`, `.no_menus()`, `.keeps_enter(\|root\| bool)`, `.choose(root, row, press, window, cx)`, `.row_buttons(row, buttons, cx)`; `RowCommand::rename(act)`, `::copy(id, link, list)`, `::keyed(RowAction, words, act)` or `::menu(words, act)`; draw with `.field(search_field, cx)` and `.list(..)`, `.fill(..)`, `.column(..)`, `.strip(..)` or `.measured(..)` | When opening a reader narrows a measured list, keep the whole chosen row at its old height on the screen if it fits. A measured list keeps other blocked commands’ reasons inside the active row. A link in a row takes the press with any modifiers. Ctrl+click on the row itself opens the object beside, and is a click when the row has no such command. The active row follows a newly opened object and comes into view when the keyboard returns. With no active row, Tab shows the first drawn object without opening it. Its accessible name also identifies its menu button. A blocked move wraps the hint in the right half of the row to leave the start of the next title in view. While a search field has the keyboard, the live row has the fill and the bar at its left and no frame. A press, a key or an action that names a row takes priority. Use `KeyList::loading` for a list that is still loading. Holding Delete, Enter or Space on a row acts once, even when another row takes its place. Every list of a page, and a long list with a search. A list can be a `strip` at one width and a `fill` at another. See [Key lists](#key-lists) |
| Virtual list (`virtual_list`) | `uniform_column(id, &UniformListScrollHandle, count, visible_rows(cx, \|root, at, window, cx\| Option<row>))`, `measured_column(id, &ListState, \|at, window, cx\| AnyElement)`, `placed_rows(..)` | A long list that builds only the rows in view, in a column that keeps its bar's lane. The list leaves space to scroll past a result only when the result can cover it. Use `uniform_column` when every row has one height and `measured_column` when rows have their own. Use `ListState::splice` on changed rows so the scroll bar keeps the heights of the rest. Use `virtual_list::reveal(&list, row)` to bring a row into view after a fold or resize. In a `uniform_column`, a press does not move the row under the pointer, also when the edge cuts that row. A key brings its row whole into view, including the first Tab stop after a scroll |
| Two columns of one text (`columns`) | `columns(pieces, (width, gap), &ColumnsTop, &ScrollHandle)` | The parts of a long text that have different heights, such as a stat block. A `Piece` stays in one column, and says whether a section starts there. Keep the `ColumnsTop` in the page's state. The pieces are not lazy, so give it one entry, never a list |
| List place (`list_place`) | `root.pages.lists.keep(&PlaceKey, &handle, count, \|row\| Some(RowKey::of(&id)))` | The row at a list's top, kept by the window for each list, campaign and view ([Lists and rows](#lists-and-rows)). Use `measured(&key, &state, rebuilt, ids)` to read the order only on a rebuild. For an indexed list, call `rebuilt_by(&key, old_count, locate)` before `keep` when rows change. For each old row it asks for, give the row’s key and its new position if it remains. For a row with several notes use `regrouped_by` and give the new row’s key with its position |
| Key table (`key_table`) | `key_table::actions! { pub(super) Action, KEYS { Next [Chord::Ctrl("enter")] => "Next turn", } }` or `KeyRow::new(action, chords, words)`; `key_table::find(KEYS, key, modifiers, ctrl)` in a key listener, or `key_table::bindings(KEYS, \|action\| .., cx)` for GPUI actions; `Section::new(heading, KEYS)`, `::in_mode(heading, when, KEYS)` or `::in_field(heading, when, KEYS)` for the Keys panel | Use `key_table::once(event, window, cx)` in a command listener to stop repeats, including an unmarked second press. For a shortcut that toggles a panel, call `key_table::hold` in the window interceptor after checking `waiting`, before GPUI dispatches the binding. A binding that submits on Enter calls `key_table::submitted`. Leaving the window clears held keys. Each row is an action, its chords and its words. A key exists only as a row: the dispatch and the Keys panel read the same rows. The design lint refuses a `KeyBinding` made elsewhere (`key-by-hand`). `gui::keys` holds the common and navigation tables (`APP_KEYS`, `PAGE_KEYS`) and each page's sections. A test refuses one keystroke in two rows that are live together on a page (`key_table::clashes`). The app's Escape and Ctrl+Z rows give the order of every press of those keys (`Section::orders`), so one page row of such a key under them is no clash |
| Panes (`panes`) | `Pane::new(id)` or `Pane::editor(id, header, body)`, then `.header(..).find(&handle, placeholder).footer(element).messages(lines).compared(texts).child(..)`; `.fixed()`, `.foot(px)`, `.reads(title)`, `.find_in_header(&handle, title)`, `.scroll(&ScrollHandle)`, `.scroll_ruled(&ScrollHandle)`, `.note_column()`, `.inset()`; `panes::on_read(reader, cx, read)`, `ListDetail::new(id, EdgeColumn, list).detail(reader)` | Task columns with splitters, and messages in the footer. The scrolling body leaves room for the first roll when a number gets the keyboard. `.fixed()` is for a body that owns its scroll. `.reads(title)` names the document that takes the keyboard (`FindHandle::focus_reader`). `find_in_header` names it when the header holds the find bar. `on_read` reports a press, scroll or reading key in the reader before a link opens. `.note_column()` is for an editor that fills the width its neighbours leave. See [Panes and footers](#panes-and-footers) |
| Form layout (`panes`) | `FormLayout::new(width)`, then `.groups(first, second)`, `.groups_width()` for a fixed save row, `.with_instructions(fields, instructions)`; `FormLayout::pair(first, second)` | Use groups for a single scroll and pairs for related fields |
| Edge column (`edge`) | `EdgeColumn::new(ColumnId, Side, natural, min..=max).page_keeps(px).spans(px)`, `EdgeColumn::list(ColumnId, natural, min..max)`, `.width(room, cx)`, `.render(room, content, window, cx)` | A side column with a splitter on its inner edge. It follows the window until the edge moves, then keeps the DM's width after a restart. A saved column is the harness target `column <key>`. See [Columns and side panels](#columns-and-side-panels) |
| Pane steps (`pane_step`) | `pane_step::list_home(list, window, cx)`, `home(handle, window, cx)`, `home_action(act, window, cx)`, `request(id, window, cx)`, `neighbor(at, count)`, `stop(name, element)`, `leave(page, window, cx)`, `form(context, leave)`, `page_form(context, leave)`, `saved_page_form()`, `held_form(id, kind, name, show)`, `held_row(what, name, link)` | A held form is one link in the page header with its kind and name. If the words do not fit, the name takes the space next to the draft icon. The hint and accessible name keep the full description. After a search field or picker takes its own Escape, the next Escape leaves the inline form. F6 and Shift+F6 go through every `Pane`, every column of `ListDetail` and `EdgeColumn` and every `PaneStop` surface, in the Tab order of their first stops. F6 gives back the control it left in a pane while that is still a Tab stop, else the pane's first stop, never a splitter. It waits while a raised layer shows. When a form, a dialog or a panel closes, the keyboard goes back to the control that had it before, if that control is still drawn. If a link keeps the keyboard until the DM moves into the panel, closing the panel returns to the link. On Run, a press in the rail or the stat block keeps the field that had the keyboard (`Origin::fight_field`). When the last side panel closes, `pane_step::return_from_panel` gives the keyboard back to that field. If the opener was a button or the field is gone, the page takes the fight keys. A dialog that the run page draws (setup, fight and results) gives them to the page too. When only one control goes away, the latest before it in the same part of the window gets the keyboard, but never a text that the DM left. Another page ends the return. Call `list_home` for the list of the page each draw, and `home` for a document: Escape goes back only to a list. Use `home_action` when the page must choose which editor gets the keyboard. Otherwise `Segmented` offers its selected tab. Only a button or field with the requested ID takes the keyboard on this draw |
| Page header (`title`) | `Header::new(name).tabs(Segmented).count(Option<words>).status(Option<StatusLink or MenuButton>).quiet(act).main(act).more(item)`, then `.draw(room, window, cx)` with the page's width; `.scope(Option<Dropdown>, least, window)` for the one menu that chooses what the whole page shows (the sources of the Library). It stands after the name, and `least` is the width that it keeps. `.picker(Option<control>, width)` takes that place for a control that keeps its width (`Find member`); `.switch(Option<Switch>)` for a setting of the whole page; `.held(Option<StatusLink>)` for `pane_step::held_form`; `.news(Status)` for what work in the background says | One line, one height and one rule on every page. The main act gets the frame and Ctrl+N. Session uses `title::header` to wrap actions beside Lookup, while recording or editing details. On one line `title::header_line(heading, actions, held, tight)` cuts the heading first; its link to an unsaved form stands after the acts, which follow the title there. See [Page headers](#page-headers) |
| New key (`new_key`) | `Button::new_key(window, cx)`, `MenuButton::new_key(window, cx)`, `new_key::claim(words, press, window, cx)` | The one act of Ctrl+N. The first claim in a frame has the key, and its words stand in F1. `Header::main` claims it for you. Claim it yourself only for an act outside a header. Call it while the page is built |
| Scroll (`scroll`) | `scroll_column(id, content)`, then `.fit()`, `.on_page()`, `.reading()`, `.ruled(bool)`, `.foot(px)`, `.tracked(&ScrollHandle)`; `scroll::sideways(id, window, cx)` for Markdown tables, `scroll::prose_rows(id, usual, count, (scroll, foot), window, cx)` | `Sideways` uses one handle for the moving columns and their bar. The table reserves a lane across both halves. `prose_rows` returns a row count and a probe for the form. The count function gets the number of whole lines that fit after the other controls, with a minimum of `usual`. With zero, the caller can choose what to show when the form already scrolls. Use `.fit().reading()` under a fixed heading for a short passage that can grow. The reader’s focus frame starts `XS` before its text edge, so the words and the scroll bar keep their places. On a plane, the whole visible column takes the wheel, including the 8 px before its text. The column reserves an 8 px lane. The thumb widens from 4 to 8 px on hover without moving the text. The bar shows whenever the content runs more than 2 px past the column. Give empty space under the content with `.foot(px)`, not with padding. The room that a result takes over the last rows counts as empty space too. The note editor already includes the space for writing in its click target. The column counts this space separately from the result and adds no padding for it. No bar shows for that space alone. When the DM scrolls into the space, the bar comes, because rows are then hidden above. The bar stays while the DM drags its handle. The keyboard stops on a reader when words are out of sight: below it, above it, or under a result. A result behind a dialog hides none. A `.fit()` column in a menu or a dialog gets no room for a result. Give one that stands on a page `.on_page()`: its last row then goes clear of the result, and its height does not change |
| Reveal (`reveal`) | `reveal::revealed(element, Option<Align::{Least, Top}>)`, `reveal::reveal(align)`, `reveal::ask(bounds, align, window, cx)` | Bring a row into view, for one frame, in the kit scroll around it. See [Motion and scrolling](#motion-and-scrolling) |
| Die (`d20`) | `d20::turn(id, Option<Natural>, window, cx)`, `d20::die(face, turn)`, `d20::color(face)` | A line icon of 24 px with the number in it: gold for a natural 20, muted for a natural 1. Its outline starts at the text edge. The accessible name of the line says `Natural 20` |
| Motion (`motion`) | `motion::follow(id, &who, place, Length, begin, window, cx)`, `motion::tint(id, &what, sign, window, cx)`, `motion::entries(id, owner, keys, window, cx)`, `motion::less(bool, cx)` | Where to draw a thing on its way to its place, how strong the tint of a change still is, and how far each new row of a small list is open. See [Motion and scrolling](#motion-and-scrolling) |
| Focus (`focus`) | `kit::fully_visible(bounds, window)`, `focus::tab_stop(element, &FocusHandle, Ring, window, cx)`, `focus::own_stop(&id, window, cx)`, `focus::type_ahead(..)`, `focus::restore_if_visible(&FocusHandle, window, cx)`, `focus::cut_past_ring(element)` | A Tab stop draws the ring and brings the control into view. Restore a visible stop to keep the scroll position. A whole control can touch any edge. An empty or partly hidden control cannot take focus on return. The ring of a reader or link starts `XS` before its words, and that of a quiet button `S`. A scroll column and a list of the kit leave this room (`scroll::EDGE_ROOM`). A box of your own that cuts wide content uses `cut_past_ring`, with links and `flush` buttons only |
| Undo (`undo_key`) | `kit::acts`, `kit::undo_button(button, press)` | Each button takes back its named step. Both keys compare the next steps in the store table, including parked drafts. Name the draft before acting on a hidden row. The action ticket and the visible record decide whether the key must ask. A refused step can offer named copies of repair values until the next attempt. Each swap says which words it can remove. After a refused Redo, **Recent actions** offers **Copy text** for those words, including saved names and loot lines. Show the action and an excerpt. Include the same words in the button’s spoken name. For whole notes the action gives the name and the copy includes all file properties. See [Messages and results](#messages-and-results) |
| Drag (`drag`) | `drag::source(element, Option<(Entry, Ghost)>)`, `drag::WholeNote(Entry)`, `drag::in_place(element, payload, start)`, `drag::target(element, accepts, on_drop)`, `drag::target_with_feedback(element, mark, on_drop)` | Use a chip for a transfer. `WholeNote` is a section that no link can name, for a target that shows the whole note. Use `in_place` when the source follows the pointer, as on a canvas or a column splitter |
| Find (`find`) | The editor puts Find below its text with one gap of `S` above it. `Pane::find(&handle, placeholder)` or `FindBar::new(id, &handle)`, with `NoteEditor::find`, or with `find::searched(find, reader)` around all that a reader draws. In it, `find::line(row)` makes the labels of a row one line, and `find::fold(find, id, open, text)` holds a text that opens while `FindHandle::holds(id)` | Share a `FindHandle` across the documents of one pane. Before drawing text with new words at the end, call `FindHandle::appended` to select the first match if there were none, without scrolling. Keep no list of words for Find: in `searched`, each label and each document gives Find the words that it draws, and marks them where they stand. A marked passage skips blank lines. A selection includes the line breaks. Find draws a heavier line with short ends below each match within a passage. The current match has a line above it instead of the short ends. Both show through a selection. Two copies of one reader need a fold key of their own. While the input method composes text in either field, Escape and Enter issue no Find or Replace command. If a roll changes or disappears, the menu returns the keyboard to the field that had it. So does choosing a preview or a roll outside combat. In Replace with, the first Enter leaves the note alone unless the DM edits the field or leaves it first. Escape from the menu leaves Replace ready to use. The bar offers Match case and Whole word, and wraps in a narrow pane. `FindHandle::stacked_height` reserves space for the fields and controls when two editors share a column. Both replacement buttons wait for a match. In editable text it also offers Edit match and Replace, and says how many matches it skipped. After the last match of one document, Replace goes on to the next document |
| Note editor (`note_editor`) | `NoteEditor::new(id, Snapshot, NoteLinks).handle(&NoteHandle).name(..).fill().rows(n).measure(width).page_takes_ctrl_enter(bool).document(NoteFile).rolls_of(id).file(path).on_edit(f).on_step(f).on_move(f).on_note_link(f).on_table(f).scroll_in(&ScrollHandle).lands(&Landing).find(&FindHandle).entry(name).managed(..).above(element)` | Edit [formatted words in place](#notes-and-templates). Holding Enter can add lines. Enter in the link picker and Ctrl+Enter on a link act once per press. Escape ends composition before the form can close. The handle’s hint wraps with and without the keyboard. In an empty field or pane at rest, scroll only when the hint itself needs more room. A click below the hint starts the note. The blank area after the last line also accepts clicks and drops. It stays in the scroll range. The bar appears when words go out of view, including above the note after a scroll. The caller’s draft owns the Markdown, revision and typing history. Each editor follows its snapshot by the logged changes. For Undo of an addition, follow the original insertion through edits and its own Undo and Redo. An editor keeps the first line visible if hiding it would interrupt a drag or move the caret during typing, Undo or Redo. If the title hides after the first click, a second click at the same place still selects the word the DM clicked. A change to the words ends the sequence. `on_edit` takes an edit to the draft and answers in the same call. `on_step` asks the draft to undo or redo. An image can go only into the same visible editor on the same page or in the same side panel, at the same place in the same words. An import keeps its place while it is valid. A new import can start after the words or selection change, or after Lookup moves between its tile and the side panel. The editor counts skipped images. For each reason it lists up to three file names and counts the rest. It identifies a single paste by which request it came from. `rows(n)` gives the text a scrolling field of n lines. While the DM types in it, the page shows the whole field, also when the window gets a new size. After a resize, of a field that is higher than the page, it shows the line of the caret. `measure(width)` is the line width for a caller that has its own. `scroll_in` puts the note in the caller's page: no box and no fill, its words at the page's text edge. In a note with `fill` or `scroll_in` the text cursor shows the keyboard. Use `fill_card` where the card marks its editor and Find moves with the card. While the note has the keyboard and nothing is open, a 2 px line at its left edge shows it. `lands` lets the pane's typed jump to a heading land on the note. `task_end` puts the control one `S` after the formatted words. On a wrapped task it stays beside the first line. Opening the same words for editing keeps the control in place. The text area keeps its writing width. When the editor shows different source text or an input method is composing, keep the control at the right edge. `managed` names the blocks the caller manages (a world entry's Splat data): Up and Down skip one, a press opens it whole, and it reads as one muted `Small` line. When typing takes the caret past the last line in view, the pane scrolls so far that a quarter of it is free below the caret. A click and an arrow key scroll only as far as they must. When the pane shrinks, keep a visible caret in view even after the keyboard moves to the other editor. If the DM is reading a plan above the note, keep the plan in view. `above` puts a part of the page over the text in the same scroll: it is no part of the note or its keys, and a change of its height moves no line that the DM types or reads |
| Note handle | `NoteHandle::new(placeholder, window, cx)`, `NoteHandle::part(..)`, `.read(cx)` (`NoteRead`), `.toggle_source(window, cx)`, `.is_source(cx)`, `.caret(cx)`, `.set_caret(byte, window, cx)`, `.select(range, window, cx)`, `.show_passage(range, window, cx)`, `.show_match(range, window, cx)`, `.follow(&Snapshot, window, cx)`, `.focus(window, cx)` | A note editor's state that the page keeps, one per note and place, in bytes of the note's Markdown. A new handle is at rest: nothing is open and the whole note is drawn. The page writes words only to its draft. `insert_link` uses the selection or caret, or the page’s choice of a block at rest. Show the new link and put the caret at its end |
| Sections menu (`note_outline`) | `note_outline::button(id, trigger, word_count)`, `note_outline::choices(&headings, jump)` | Build choices when the menu opens, from the note’s current headings in order. Repeated headings show their occurrence and count |
| Markdown (`markdown`) | `markdown(id, source)`, then `.roll_occurrence(occurrence)` for the rolls in an action, `.document(NoteFile)`, `.rolls_of(id)`, `.in_row()`, `.entry(name)`, `.find(&FindHandle)`, `.jump_in(&ScrollHandle)`, `.lands(&Landing)`, `.excerpt(Option<&Excerpt>)`, `.compact()`, `.full_width()`, `.wide_tables()`, `.ends_flush()`, `.start(byte)`, `.end(byte)` | Every Markdown document, including links in table cells. A wide table clips cells and insertion buttons above its sideways bar. Use `written_with_tasks` for a formatted note with the same task actions as the editor. A Level column needs an explicit marker to roll. With `.in_row()` a preview of one source line keeps its width between draws, even when the words wrap. A link to a handout or media file shows its label or file name in the usual text colour, even while editing the paragraph. Its label offers no note repair, Lookup link or roll, even in bold or in a rule. A missing canvas keeps its repair action and counts as a broken link. An explicit `.md` ending names a note. For a read-only passage, keep `markdown::Excerpt::new(document, bytes, scroll)` with the visit. It reveals the passage and marks it briefly with the same underline as a search result. See [Reader parts](#reader-parts) |
| Tile prose | `TileProse::new(id, words, size)`, `.section(body, scroll, follow)`, `.on_task_press(hint, act)`, `.on_task_visible(report)`, `::show(markdown, size)`, `::preview(words, width, height)`, `::heading(title, first, size)`, `note_editor::tile(id, snapshot, links, size)` | A note, an entry or an editor in a DM screen tile. A section reader and editor omit the space above a heading on the first visible row, also in Arrange. Empty lines keep their place in the editor. A task's optional hint is also its accessible description. Report the source byte only when the whole box is in view. The design lint (`tile-prose`) keeps the tiles to it |
| Card preview | `markdown::card(words, width, height, hits, window)` | A clickable excerpt with the reader’s source positions. Give its `width` to the editor that opens there as `measure`, so the lines break at the same words. It keeps only complete lines, with an ellipsis when more follows |
| Picture | `markdown::image_preview(id, path, name, PictureForm)`, `markdown::framed_image(id, path, name, opens)`, `markdown::picture(path, fit)` | A whole thumbnail, a round portrait or a banner (`PictureForm`), a picture fitted to its frame or a background without a control. A framed picture is a control only while `opens`, and it leaves a click with Shift or Ctrl to its host. The note and viewer use the same loaded picture for its size and its controls. A read error stays inside a fixed frame and gives the details on hover |
| Comparison (`comparison`) | `DraftComparison::new(id, draft, disk)`, then `.source()`, `.file_first()` and one of `.note_file()`, `.plain()` or `.compare(f)` as needed | The default compares Markdown bodies. `note_file` compares every line and finds headings only in the body. `plain` gives only the count. For custom row keys in a complete note, use `Aligned::note_by_line`. Marks changed lines and hatches missing ones. Shows the count, Previous and Next, and a copy button on each side of the selected change. It follows the draft as the DM types. See [Keeping a draft](#keeping-a-draft) |
| Empty search (`empty`) | `NoMatches::new(field_id, things, words)`, then `.line(words)`, `.act(Option<Button>)` and `.link(Option<Link>)` | A search of a page that found nothing: the line with the DM’s words, then `Clear search`, which empties the field with that id and gives it the keyboard. `act` and `link` come after it: **Create “words”**, or a link to a wider search. `line` is for a line that names the place too |
| Empty state (`empty`) | `empty_state(glyph, title, body, Option<action>)`, `empty::with_link(glyph, title, (before, link, after), action)`, `empty::beside_form(glyph, title)`, `empty::steps(buttons)` | An empty pane or page: icon, serif title with no full stop (`Nothing planned yet`), purpose and one next step, at the top with normal padding. Omit the invitation to create while the creation form is open. `steps` separates first steps by `L` across and `S` down. A page’s own empty state comes from `pages::page_empty(page, …)`: its body starts with the page’s purpose line (`Page::purpose`), and the no-campaign state uses the same line |
| Pager (`pager`) | `Pager::new(section, previous, next).count(words).on_turn(f)` or `.icons(name, f)` | Previous and next for a part that shows one page of a list |
| Rail item (`nav`) | `NavItem::new(id, glyph, words).compact().selected(bool).key(words).waiting(bool).count(Option<Button>, room).hint(..).on_click(f)` | The rail only. A compact page button keeps a full `MIN_TARGET` instead of the usual `Scan` height. A page is selected with the fill and an accent bar. A press hides the hint until the pointer leaves the item, so the hint never covers the page that the press opened. With a key, the item is a panel beside the page: its accessible name is its word alone, and open is its expanded state |
| NPC card (`npc_card`) | `npc_card::npc_parts(..)`, `npc_card::controls(..)`, `npc_card::actions(..)`, `npc_card::source_rows(..)` | The warning names the table file and the built-in substitute. The rolled NPC and its rerolls in a note, World and Lookup. Use `SaveKey::Note` for Enter in the note and `SaveKey::on_card` for Ctrl+S when the card has the keyboard |
| Tooltip (`tooltip`) | `.with_tooltip(words)` on an element with an id (`WithTooltip`), `tooltip::above(element, words)`, `tooltip::anchored(id, words)`, `tooltip::anchored_named(id, words, name)` | Hints and blocked reasons. The kit measures the visible part of a button to leave it clear when its pointer hint opens below or above it. `above` keeps the element and the text below it in view. `anchored` shows without the pointer and stays clear of its control; the caller decides when to show it. `anchored_named` lets a test check its bounds |
| Target | `named_target(element, role, label)`, `target(element, test_name)` | Give a custom control a role and a label the harness can also find. Use `target` only for test names, such as ids or layout markers |

### Menus, drop-downs and choices

Each window keeps its open menu, drop-down, popover or picker, and its dialog, in its own layers
(`kit::layer`). A page keeps no open flag, and a layer open in one window is not open in another.
A window's state never goes in a GPUI global: the design lint finds one (`window-state`).

**Opening and closing**

- One press on another menu trigger closes the first menu and opens the second. A press on a list row closes
  the menu or picker and opens the row. A press on a text field closes it and puts the keyboard in the field.
  The same holds while the values of a filter show. Another outside press only dismisses the layer. It changes
  no data and moves no splitter. The note editor counts as another place: a press there can open a block or a link.
- A close by a key (Escape, or Enter or Space on a choice) gives the keyboard back to the control that
  opened the layer. A close by the pointer leaves it where the pointer put it.
- A menu acts on the row that it showed when it opened. It keeps that object's commands when rows move.
  When its row goes away, the menu closes.
- A trigger reports whether its menu is open. A closed drop-down or picker reports its full value.

**Place and size**

- A layer opens under its trigger, or above it when it does not fit below and there is more room above.
  It can use the whole height of the window, less `S` at each end, and stays between the sides of its
  pane, clear of the splitter and the scroll bar. `layer::in_window` lets one use the whole width too
  (the rail's campaign menu).
- `Pane` and `EdgeColumn` set the sides. For a header above a scrolling column, put
  `kit::layer::scroll_room` around both. For a line over several columns, `layer::column_menu` keeps a
  menu in the column under its button (the Session page's **More**).
- A long layer scrolls inside itself, with its scroll bar clear of the choices. The bar shows only when
  more choices are out of view. In narrow room the words wrap.
- When a list would cover its marked object, slide it left or right inside the pane. Keep the list
  above or below its trigger as before. If neither side fits, keep the usual position.
- A menu that opens at a place rather than a control (the note editor's link picker at `[[` or `/`)
  keeps the same room, width, keys and close rules. Its owner opens and closes it.

**Keys**

- As a menu opens, its chosen item, else its first enabled one, has the keyboard. The menu of a right
  click in a note starts at its first enabled one (`LayerMenu::opens_at_first`). A link to one choice starts
  on that choice. If the choice is gone or blocked, the menu keeps the keyboard. Up and Down move over
  the enabled items and wrap. Home and End go to the ends, Page Up and Page Down move one view, and a
  letter or digit goes to the next enabled item that starts with it. Enter or Space acts and closes the
  menu, also when the item is out of view. These keys come before the page's own keys.
- The item with the keyboard comes into view as the menu opens and after each key.
- A menu of a control opens below or above it. A menu at the pointer that fits on neither side moves up until it fits in
  the window, and scrolls only when it is taller than the window.
- When a sync removes the item with the keyboard, the menu stays open and keeps the keyboard with no
  item active, so a key never acts on the choice that took its place.

**Items**

- A menu knows each choice by its identity, never by its place. App words are their own identity
  (`MenuItem::new`). A choice of the DM's data takes its object's id
  (`MenuItem::keyed`, `Dropdown::keyed`), so two encounters of one name stay two choices.
- The words wrap, and the accessible name keeps the whole label. A line under them says what the choice
  is (`detail`) or why it is blocked (`Already first.`), at the words' own edge. A blocked item takes no
  press and is no Tab stop. The item can show the key that does the same outside the menu (`key`), in
  faint `Small` at its end.
- A menu where one item has an icon or a check keeps that column for every item, so all words start at
  one x. A checked choice shows `icons::OK`. On hover a row shows a `selected_mark` edge against
  `raised_hover`.
- Put Remove and Delete last with `removal()`.
- Radios, checkboxes, toggles (`Button::selected`) and tabs (`Segmented`) are other parts.

**Row menus**

- A row menu is a quiet `⋯` over the right end of the row, named `More actions for <name>`. It shows under the
  pointer and on the keyboard's row, and not on a row that is only open. A row of words that `…` can cut
  (`Row::only_words`) keeps no room for it, so the words keep their width when the row opens. On the keyboard's
  row and beside an open menu, `…` cuts the words before the button. Under the pointer the button covers
  their end with the fill of the row. A row that is unsaved, or has columns, a count or a control at its end,
  keeps the room. Right-click, Shift+F10, the Menu key and the button open the same commands for the same object.
  The menu holds Remove and Delete. It opens under the row, or above it without room, so the row can be read. It
  starts at the pointer, also in a wide row. A key opens it at the start of the row. Two rows still open the menu
  at its button: a creature in the Setup of a fight and a campaign in Settings.
- For a wide row with content that takes its natural width, `Row::menu_after_content` puts the button
  after the content. Keep its space even when hidden so hover cannot reflow the text.
- Each row menu has one order: the acts of the page, `Pin to DM screen…`, `Open in Lookup`, `Copy link`, the
  ways to the file, `Rename…`, then Delete. `RowCommand` knows its place (`key_list::Place`) and the menu
  sorts by it. A page gives its commands in any order. The menu at the title of a World note and the one in
  the details of an encounter sort by the same places (`key_list::in_order`).
- `kit::Keys` takes the subject from the row’s accessible name, including any detail that tells it apart.
  Keep the subject when another row is selected. A list with its own rows uses `IconButton::more` with
  the same name and number as the row. Use `menu::shows_on_hover` and `IconButton::on_row_hover` to
  show the button without adding a Tab stop.
- The row paints one hover or selection fill behind its arrow, name and `⋯`. The arrow and the menu
  have separate targets, and neither opens the row. The list keeps its one Tab stop.

**The Filter menu**

- Each fact is a quiet section of the menu, with its caret, its label and the count of its chosen
  values. Its choices open under it, inside the menu, so none lies over another control. Each section opens
  and closes by itself. The sections scroll when they are taller than 70% of the window or than the room
  for the menu.
- Each section tells a screen reader whether it is open, and Tab reaches each section and then its
  choices. A label that needs more room is cut and shows its whole words on hover and keyboard focus.
- The challenge has one button for each rating. One press chooses that rating, a second one the range between
  the two, and a third one starts again. It is open when the menu has the facts of creatures alone.
- When counts include more than the current matches, use `counts_help` to say what they include
  above the first value in both Filter and its shortcuts. Omit the label for ratings without counts.
- A click inside keeps the menu open. A click outside it or Escape closes it, also with rows open. The rows
  open again as the DM left them.

**Drop-downs**

- A drop-down looks like a field with the chosen label, and a caret at its end. It has `Read` height and
  regular `Body` type. A label that is cut shows its whole words on hover, and its accessible name keeps
  them. A short label can show in the control while the list keeps the whole one (`trigger_label`).
  A label that adds to the choice (`Creatures 344`) is also the hover and the accessible value.
- Its list is as wide as the control. Rows are at least `Read` height and wrap their words. Groups have
  a rule between them (`group_at`). A command (`Add campaign`) follows the choices below a rule.
- A blocked drop-down or picker shows a lock in place of the caret. It is still a Tab stop and still
  opens. Its reason is the first line of its layer. A drop-down then shows its choices and lets the DM
  choose none. A picker shows only the reason. The reason is also the control's hover and its accessible
  description.
- In a blocked drop-down with commands, the choices keep their place. A rule, the reason and the commands
  that still act follow them, so no row moves when the block comes or goes with the menu open.

Words on hover alone are a tooltip, at most `TOOLTIP_WIDTH` (320 px) wide. It also shows while its control
has keyboard focus, and its words are the control's accessible description.

### Pickers

A picker chooses one object from a list that can grow with the campaign. `Picker` is a button with a
layer. `Hosted` is the same list beside a field that the page owns.

- Use `picker::menu` for a `Hosted` picker with a header above the search. It keeps the
  search in view and gives the list the remaining height. Use `create_as` to preview the
  exact name that Create will use. If the name is unavailable, keep the matches. Give
  the reason unless the list already shows that exact name. When the keyboard selects
  a row, show any title or detail that was cut. Use one hint when both were cut.
  Put it below the scrolling list inside the menu, clear of the search, any refusal
  and the other choices. Use up to a third of the menu’s available height for the words.
  Leave the full choice in the accessible name.
- For suggestions on the page, use `Hosted::suggestions` or its shared `layer::suggestions` when
  the page supplies the rows. Show them only while their owner has the keyboard and no menu or
  dialog is open. Include Cancel in the owner when it stands beside the field.
- For a `ChoiceList`, use `picker::Indexed::new(read)`. `read` gives the revision and the index
  together, or `None` when there is no index. The picker searches once for each change of the words or
  the revision and reads only the rows in view. The key of a choice is a `kit::Identity<V>` for its view `V`. A number is none: it is
  the place of a row, and a sync can put another object there. `excluding` leaves out one key, `icon` and `row_at` give
  live details, and `preview` shows where a choice leads.
- As it opens, the search has the keyboard and the chosen row is active. A choice for none, such as
  `No session` (`clear`), shows first. The matches follow, then **Create “words”** and any other way to create.
  The words that take a value away, such as **Clear value** (`removal`), are the last row. That row stays in view
  under the list, and it shows only while there is a value and the search is empty.
  A fixed choice such as **No session** or **New canvas…** stays first while its label starts with
  the search words. Prefer a name that starts with those words. For part of a fixed label, prefer
  even a match inside a name. With no matching name, Enter takes the fixed choice. The DM can
  always select that choice with the arrows or a click while it shows.
  The search field keeps the keyboard while the arrows move the active choice. Press Tab to move to
  the list. The screen reader then announces the active choice, including the fixed last row.
  On an ordinary row, if the title, suffix or detail ends up cut, give the full choice in a single
  hint. Show it on hover over the cut words and on keyboard focus in the list. At the caret in a
  note, the keyboard stays with the editor, so show the hint there as the arrows move the choice.
  Keep the other choices clear when the hint fits beside or beyond them.
- With no match, say `No choices match. Try fewer words.` If **Create** offers a file path, say
  `No existing note matches.` instead. If the search finds notes outside the list, name the missing choice.
  For example, a Place search for part of an organization’s name says `No matching place.`
  Keep **Create** when the typed name is available. If Splat cannot use the name, give the reason in place of either message.
  For a note with the typed name and the wrong type, say `“Emberfall” is not a location. Its type is Organization.`
  Offer no **Create** for a name that a note or its file has, even when Splat cannot read that file.
  Name the file and the title of its note, because the list finds a note by its title. When the usual
  new note cannot have its file or its link, the reason takes the place of **Create**. The other ways to
  create stay, because a note of another type has another path.
- Typing makes the first match active. When the rows are suggestions (`suggests`), the first one is active
  before a word is typed. `preselect` can make Create active, or wait for a choice when a typed name alone is
  not safe. Then Enter goes to the first match, and the next Enter picks it. Enter picks the active row, and
  the layer closes.
- The page answers a pick with an `Answer`. `Took` clears the search. `Deferred` keeps it while the
  page finishes the choice. `Refused(reason)` keeps the search and shows the reason.
- Two objects with one name show what tells them apart: their folder or a number from `place_label`.
  Use `picker::Detail::Suffix` for a folder or number that belongs to the name. Keep it after the name even
  when the name is cut. A long name gives way first, and then the suffix loses its start. When the row also has
  facts, `Detail::PathThen` puts the folder before them and keeps the end of a long folder in view. Use
  `PickerRow::title` for the full words in search and the accessible name.
- Use `Detail::FileKey` for a file and a key. Shorten the file first. If the key is still too long,
  keep both ends. When keys share both ends, give the words that differ priority over those ends.
  Give the picker the byte positions of those differences in the full key. If the name, file or key is cut,
  show all three together when the pointer rests on the row or Tab gives the list the keyboard.
  When there is room on the left, put the hint there to keep the choices, search and table button in view.
- `choices_width(width)` gives a wider list with the detail below the name. The list stays inside its pane.
  For a file, show its name on the Create line and its destination on the next line. When Create is active
  and `Detail::Path` is too long for its row, show the full path under the search.
  `wide_rows(width)` gives each object one line and the list the free height. There `PickerSource::sides` puts short facts at the right edge and
  names a group of rows in a column at the left, beside its first row. Use no heading line between rows: it
  would move them while the search changes. For a narrow list use `stacked_rows(width)` to put the facts and
  any detail under the name. Leave `S` between pairs. Give every row the same height, even when one of the
  facts is absent. In either layout, show a cut name in full when the pointer rests over the name or
  the keyboard moves to the row. Leave its facts in view for both. Place the hint below a short list when it fits.
- **World type** lists the built-in types. `Another type` searches the campaign's own types and takes a
  new one. It says why a word cannot be a type. When a parent is not available, keep it visible by name until the DM clears or replaces it.

### Buttons and actions

- Use regular type for secondary and quiet buttons. Quiet actions use muted words at rest and
  full text colour on hover, keyboard focus or selection.
  Use `Button::row_add(id)` for Add on each search result or suggestion, with the object in its
  accessible name. Keep an icon when it identifies an action in a list or shows a direction.
  Omit one that only repeats the words.
- Give `button::line` one or more actions at the text edge. It hangs a quiet button's padding in the
  gutter, so its words start at the edge. Where a splitter or scroll area leaves no gutter, use
  `flush_line`. After a field or at the right edge, use `inline_line`.
- Start a row of actions and other content with `button::toolbar(first)`, or `flush_toolbar(first)`
  where there is no gutter. Add fields, counts or status after it.
- A flush button that keeps room for a longer label (`reserve_label`) starts at the edge too. The room is
  after its words. Every other button centres its words in the room.
- A label wider than its room ends with `…`. Its accessible name and its hover keep the whole label. The
  rows above do this for each button (`Button::fit`). `Button::width(window)` measures the configured
  button.
- End a form with `button::form_actions(cancel, commit)`, or `inline_form_actions` beside a field.
  A destructive choice comes last, `L` after the safe ones. See [Inline creation](#inline-creation).
- `Button::key_when(words, shown)` keeps the width of the button when its key does not act now, and the
  words stand in the middle. `Button::key_slot(words, shown)` keeps the space after the label instead.
- A blocked button, section heading, checkbox or switch stays in the Tab order. Hover and keyboard
  focus show the reason, which is also its accessible description. It is dim at rest and at full
  contrast while it has the keyboard. Enter, Space and a click do nothing.
- Only the main act of a page header has a border: `New …` on most pages. On the
  [Session page](#preparing-a-session) it is `Play session`, `Return to play` or `Resume session`: `New …`
  stands over the list of sessions and in the header's menu. Other header actions are quiet. Only one
  accent-filled primary action can be visible: the first that the window draws, or the dialog's. Keep
  `Next turn` primary on the live Run page and secondary in the strip.
- A status link, such as `Running · Round 2`, opens its state. An on toggle uses `selected`, its word and
  an icon or check, without accent fill. Use red only for an action that loses something. Keep Delete
  and Remove in row menus.
- Every control that takes the keyboard is a Tab stop with an accessibility role and name. A page
  element that the DM can press needs a kit part, or `kit::focus::tab_stop` (`focus::stop` where no
  window is at hand) with `.role(..).aria_label(..)`. `tab_stop` tracks the handle, draws the ring and
  brings the control into view. The ring is `Ring::Border` on a dark surface, `Ring::OnAccent` on a
  filled primary and `Ring::Edge` on a part with its own border. The design lint finds a ring or a
  `.focusable()` written elsewhere (`ring-by-hand`).
- A link has the `Link` role and is at least 24 px high. A shorter word keeps `XL` of width from the
  link's own minimum size, so two short links share no press area when 8 px (`S`) or more is between them. An icon before the
  words is not underlined.
- Use `Button::history` for Back and Forward in the rail and Lookup. The rail names the destination.
  Lookup names the direction and says which history it uses. A lone arrow elsewhere needs a word (the
  lint's `arrow-label`). A step up to the parent shows the back arrow before the destination, such as
  `Recordings`, `Events` or `Party`. A control that crosses pages says `Open in Library` or `Open in Party` for an
  object and `Open Settings` for a page. Use `Back to fight` to return to a live fight.
- An action that opens a form or a question before it can commit ends in `…` (`Button::opens_form`).
  Keep that mark off an immediate action such as Add folder. Give an overflow button the name
  `More actions for <object>`.

### Text fields

- A field has an accessible name and at least a 24 px target. Numbers are left-aligned, so the caret
  stays off digits. Placeholders use faint `Body` words.
- A form input or an editor with a fixed number of rows uses a well and a hairline edge. An editor that
  fills its pane uses the surrounding surface without an outline. The first shows a 2 px focus edge
  (`field::frame`). In the second the text cursor shows the keyboard. Focus moves nothing on the page.
- The caret is 2 px wide in the focus colour, so the DM finds it on an empty line from a seat.
- A one-line field is `CONTROL_HEIGHT` (30 px) high, a button's default height. Its words start `S`
  inside the edge, where a drop-down's do (`XS` in a `tight` field: an amount, dice).
  If a footer or a window notice takes space from the bottom of the form, keep the whole focused
  field visible. Leave the scroll position alone if the DM already scrolled away from the field.
- A press in a one-line field does not select a row around it. Use `kit::row_control` for a control
  inside a clickable row, and `Keys::row_buttons` for the buttons in a row of a key list.
- Tab reaches Clear and any button or link at the end of a field. Enter on that control has the same
  effect as a click. The input keeps its own Enter action and list keys while it has focus.
  Escape still clears or leaves the whole field. Ctrl+Z and Ctrl+Shift+Z follow the same order
  as in the text. A change to the words returns the keyboard to them. If a later action comes
  first, the keyboard stays on the control. When the control opens a menu, Escape closes it
  and returns to the control. Escape, Undo and Redo leave the words behind the menu alone.
  A field inside the menu keeps its own keys.
- `TextField::with_browse(id, configure)` keeps **Browse…** beside a folder field. The field gives up
  width first.
- `TextField::masked(subject)` hides a new paste. A filled, enabled field has a **Show** button
  named for that field. Tab reaches it. Enter or Space switches between **Show** and **Hide**
  without moving the button. Show starts at the first character. Left and Right scroll half the
  field at a time. Home and End go to the first and last characters. These keys leave the
  caret and selection in place. The paste is visible only while the button has focus in the
  active window. Keep the value out of accessible names, screen reader text and drafts. Never put a
  previous sign-in or saved key into the field.
- A field's id says whose text it edits, because the kit keeps the caret, the selection and the text
  Undo under it. Make it from the object's `Uuid` (for a fight, the run's id and the participant's key),
  never from a text, a path, a name or a place in the layout. Two live fields never share an id.
- A page does not rewrite the bound text while the field has the keyboard (a trim, a format). Keep the
  typed words and store the cleaned value.
- When the program or another object replaces the field's text, its text Undo ends, so another
  object's words never come back through Ctrl+Z. The views of a note share its draft’s
  [typing history](#notes-and-templates). A digit sent to Amount from the roster counts as typing
  in that field.
- After a step of the run, the DM's next words in the session note start a paragraph of their own. The
  break is in the same Undo step as those words. Moving the caret, another write or another session
  ends the pending break.
- A list filter says `Find <thing>…`. In **All sessions**, `Find…` fits beside **New…** with Lookup open.
  Its accessible name is `Search the sessions`. Library and Lookup say `Search <scope>…`. A search
  (`TextField::search_for`) reserves room for Clear even when empty. Clear and Escape empty it and keep
  the keyboard in it. The next Escape closes the picker or panel, or goes from the search of a page to its
  list (`Keys::field`). In Lookup, Escape belongs to the
  panel and leaves the words (`keeps_on_escape`). An empty or disabled field has no Clear.
- In the search of a list, Ctrl+C with no selected words copies the link of the active row, where the row's
  menu has `Copy link`.
- When a search of a page finds nothing, use `kit::NoMatches`: `No <things> match “<words>”.`, then
  `Clear search` and what else the DM can do, such as **Create “words”**. A picker says
  `No choices match. Try fewer words.` (`design::no_matches`) unless it offers to create a file or gives
  a reason it cannot use the name. See [Pickers](#pickers).
  When a scope or filter can hide a match, offer to search more widely or remove the filter.
- Tab and Shift+Tab leave a `TextEditor` and type nothing. In a list item of the note editor they indent and
  outdent, and Escape, then Tab, moves the keyboard on.
- An editor that grows with its text keeps a fixed frame. The text scrolls inside it, and the save row
  under it stays in view. The caret stays in view when the frame gets smaller, unless the DM scrolled
  away from it. A newly selected note opens at its top, and so does the
  note that takes the place of a deleted one. Back, the list and a restart bring a note back at the place where
  it was.

### Fields and help

- All form labels are sentence-case muted `Small`. Use `Group` for group headings and `Label` capitals
  for compact captions and columns. A heading over one input is a field label.
- Help under a field or a section is muted `Small` words that wrap at `READER_MEASURE`, whatever the
  pane's width. A row's own detail line is part of its row.
- A value that something needs now (a setting that blocks processing) is the field's warning: the
  warning icon and the words directly below the control, before the field's help. It is also the
  control's accessible description. A missing value is never muted help.
- A field block adds `L` from the last line of its help or error to the next thing, so help never reads
  as the next field's. A caller adds no space after a field.

### Editable numbers

- A value that the DM can change has − and + beside the number in a bordered well. A value without a
  stepper is read-only, so the two never look alike.
- A modifier shows `+2` and `−1` with a true minus (`design::signed`) and reads back either form that the
  DM types (`−3`, `-3`, `+2`, `2`) through `design::parse_signed`. A run's Amount has its own reader,
  `Amount::read`: a leading sign is the verb (`+5` heals 5, `−7` deals 7, `=20` sets current HP to 20),
  a number or a sum (`3+4`) keeps the pressed key's or button's verb, and words it cannot read stay in
  Amount with the reason. A press whose verb the sign contradicts (Damage on `+5`) is refused, so a heal
  is never damage.
- Numbers of a thousand or more show commas (`1,000`), and a typed number can have them or not.
  `Stepper::change` shows a change (`+3`, `−1`) and its steps skip 0. `Stepper::signed` shows a modifier
  (`+0`, `−1`).
- Tab and a click that give a number the keyboard select its whole value, so the DM types the new one
  (`TextField::number`, which each `Stepper` has). The click selects on release. The next click places the
  caret. A drag or a click with a modifier keeps the usual selection. Use `focus_selected(true)` when
  opening a number from a menu.
- The well keeps the DM's words while they type. When the page supplies a different value, it replaces
  a valid number even in a focused well. So does another meaning of the number: `of 4 left`, then
  `spent, limit unknown` (`Stepper::of`). A typed number acts on Enter, on Ctrl+S or when the well loses the
  keyboard (`on_enter_or_leave`), so it is one command, one Log line and one Undo step. A press on − or +
  starts from the typed number, and both are one change.
- A wrong number keeps its words in the well and says why: `Enter a whole number.`,
  `Enter a change other than zero.` or `Enter 1 to 20.` When an action needs confirmation, use
  `Stepper::review` to keep the rejected words with the proposal and block the action.
- Escape restores the accepted number, unless the form takes Escape itself (`on_escape`). In a dialog,
  Escape in a rejected `review` field restores the number first. A second Escape closes the dialog.
  With nothing to restore, Escape goes on to the panel or the page.
- Up and Down in the well step the value, as + and − do. The wheel and the touchpad always scroll: a
  scroll never changes a value.
- At a limit, − or + is disabled. Its reason is an enclosing lock's, then a warning's, then the limit
  (`Maximum 20`), on hover, keyboard focus and in the accessible description.
- Wells in one block have one width (`stepper::well_for`), so each − and each + share an x.

### Sections

- The fold caret stands at the left edge of a heading, before its title and count. It points right when
  closed and down when open. `kit::FoldHeading` makes the whole heading the target. Left closes it and
  Right opens it. When the title is editable or holds links, the caret has its own target. The hover of
  a heading that folds, or of a title that is a menu, reaches `XS` past the words at both ends. The words
  stay at the text edge, and `kit::scroll_column` leaves that room at its left. The box of a heading and its
  ring stay at the text edge, so a box that cuts there cuts only the ground of the hover. A list of the kit leaves the same room as a
  scroll column, and cuts nothing.
- A section's heading tells a screen reader whether it is open. A section is closed at first, and then
  stays as the DM leaves it, under its id. The id does not change with the title (a count, a state
  word). A section may start open the first time (an empty campaign list's form), and its owner may open
  or close it during a search.
- A list whose rows open in place (a sheet's spells) draws the body under the row at the row's edge.

### Title lines

A title line holds a title, its context and its actions.

- Name the subject once per pane. When the DM compares two session notes, put each note’s
  number and title in its own heading. Repeat the subject on a control only if the DM could
  mistake which note it affects. Keep the target clear in the accessible name.
- The actions follow the title when they all fit on its line, `L` after it. Else they go under it and
  wrap at whole actions.
- Every action keeps its word. An action whose word does not say all it does has a hover hint
  (`Open in Library` says "This campaign’s own entries, in the Library").
- Put frequent actions after the title. Then come a plain status, a `⋯` menu, a view toggle and a
  close icon, in that order. Put infrequent actions in the menu, and actions of one open detail in that
  detail’s header.
- A view toggle changes what the page shows beside it and leaves the data alone. Use an icon with an
  accessible name, and show the hint and key on hover. It tells assistive tools whether it is on.
- A form's or a detail's own title takes the `Heading` type. What the title is may stand before it in
  muted `Small` words, `XS` from the title (a Timeline event's `⚔ Combat`). Its accessible name is the
  name, never the icon's glyph.
- A side panel's title row is a title line with its close icon.

### Page headers

`kit::Header` is one line of one height at every window width, then a rule and `L`. So the line and the
rule keep their place when the DM changes the page or opens a side panel.

- **Left:** the page's name, a menu of what the page shows (Library's scope), its views as tabs, a count in
  a few plain words, a switch for the whole page, and a state that opens what it names. **Right:** at most two quiet
  acts, the main act, then `⋯` with the rare acts.
- What work in the background says (a read, a connection) is the header's news. It stands last at the left and has
  the room that the other parts leave. Long words are cut, and new words never move a control. The hint has all the words.
- The link to a form that the DM left unsaved (`held`) stands after the count and the states. When space
  runs out, hide the count first, then the words of the news. Shorten the link next. If the draft has a name,
  show the name beside the mark. When the words no longer fit, keep the mark at its full size.
  Only then does a control change. The hint has all the words. When even the
  narrowest scope menu leaves no room for the mark, the page's name goes: the rail says it too.
- When the room ends, the header gives up one part at a time: the last quiet act first (it goes into
  `⋯`), then the count, the row of tabs (it becomes a drop-down with the same keys), and the words of the
  state and of a switch (its icon or mark stays, and the hint has the words). Then the words of the scope menu are cut, and the
  title last. The main act always shows.
- The main act is what the DM comes to the page to make. A page without one has no framed button.
- A count of nothing says nothing: hand in `None`.
- No header has a reload action. Splat reads changed files again when the DM comes back to its window.
  **Reload from disk** stands once, in Settings under **This computer**, for files that a sync changes
  while Splat stays in front, and for a campaign that got another link in its file. A page that could not read its files offers `Try again` beside the fault.
- Never repeat the campaign name.

### Inline creation

For a new session, template, World note or Library entry, put the fields first.
End with `kit::button::create_actions`. Give it the file path or the reason to wait. It shows
`Will create …` or the reason above the actions, and blocks Create for the same reason. It cuts a long
path at its start and shows the whole path on hover. When the DM can do something else about the reason (`Open
it`, `Return to editor`), use `create_or`: the button follows the reason.
Before the DM typed a name, use `create_untried`: it says the folder and no fault, and Create waits.
Put quiet `Cancel` or `Discard` before `Create <thing>`. In a focused creation form,
Ctrl+S follows the same checks as Create. A single-line name also takes Enter.
Do not submit a form from a different pane or save an entry behind a form.
Characters and encounters use their full editor from the first field. Keep the editor’s
save row in place through the first write so that it stays in reach on long forms.

- Give each field its help. Put choices such as `Choose for this campaign` before the last field.
  Keep a side action such as `Browse…` with its field.
- A short form in Manage packages ends with `button::form_with_hint`: quiet Cancel or Clear at
  the text edge when there is something to cancel, then the `Small` reason or preview, then the named
  action at the right edge.
- The form takes the width of its column, never past the clip.
- A text field may offer a menu of names inside its end (`MenuButton::in_field`). It holds the names
  that contain the field's words, and a press fills the field. The DM may still type anything.
  Pass the warning to the field too. The hint for its button then leaves the warning in view.
- Enter in a field presses Create when nothing blocks it. A typed name or folder keeps a draft for
  this campaign. A change of kind or destination alone does not. `Discard` or a successful
  Create ends the draft. During composition the input method takes Enter and Escape.
- After Create, move focus to the new object, or back to the form if creation failed.
- The Create action keeps its words while the DM types.

### Lists and rows

- Use `two_line_row` for a title and a short detail. For custom content, use
  `list::two_lines(title, detail)`. `list::title(words, selected, terms)` shows the selection
  and marks search terms. `list::detail` keeps a leading warning or error icon whole while
  the page fits the remaining words.
- Use `list::with_actions(words, actions)` to put a control or a line of controls beside a
  name or two lines. The actions follow the words by `S` and the line stops at `LIST_MEASURE`.
  The row’s rule and details can span the pane.
- Use `kit::Pager` for a list with several pages. Give each section a stable key. Previous, Next and the
  count keep that order. A direction is disabled at its end, with the reason. Omit both buttons for one
  page. Put them above rows that can change height or in a fixed pane footer, so a page turn never puts
  a different action under the pointer.
- A list row has a fixed height, or a least height when its words wrap. It paints hover in the current
  frame.
- A row's states stand apart. Hover is a fill. Selected is a stronger fill and a `selected_mark` bar at
  the row's start (`kit::Row`, or `kit::selected_look` for a row that is not a `Row`). The
  current turn is a blue fill, border and bar. A selected turn row keeps its turn look, with the mark
  beside the turn bar. The fill alone cannot carry selection: faint words on it need 4.5:1, so it stays
  near hover, and the bar meets 3:1. `tokens::states_and_controls_stand_apart` holds these floors. The
  design lint finds a selected fill written by hand (`selected-fill`).
- A list whose rows hold facts and actions puts its actions in one column after its widest facts, or at
  the far edge of every row when they do not fit. Spare width lies after the actions. Creature search
  keeps Add at the far edge.
- Wrapped actions never leave the room and stand `XS` apart. Under a name they start at the indent. An
  action wider than a whole row takes a row of its own and cuts its words there.
- A group heading belongs to its first row and stays whole with it. It has no space above it where it
  starts its column.
- In Trackers, keep the Now due heading with the notices. Separate notices with a hairline.
- A list item's mark (a bullet, a number, a task's box) stands in its own column. Each level is one step,
  and a wrapped line starts at the words' left edge, never under the mark. In a note to read, items with no
  empty line between them have no extra space, as in the editor.
- A table row has fixed cell widths and a hairline, for Markdown tables and sheets. It has no stripes. Its
  height follows its text. A table with no heading in any column has no heading row in a reader.
- A row whose object has unsaved work or a kept draft ends with one quiet mark (`Row::unsaved`,
  `kit::unsaved_mark`): the draft icon in the `unsaved` tone, named `Unsaved` for a screen reader and on
  hover. The object's title line shows the same mark. One function of the object's owner answers for the
  row and the title, so they cannot differ (`Splat::world_note_marked`, `Sessions::unsaved_note`,
  `Library::dirty`). Text that saves itself in a moment has no mark: a session note, and the text of a
  World note.
- A list keeps its place (`kit::list_place`, its data in `design::list_place`). The window keeps, for each
  list, campaign and view, the row at the top of the list by its id and how far into it the view starts.
  The view is the one value the page makes the list from (its filters and search words). A visit to
  another page or campaign, a sync, a note added above and a rebuilt list show that row at the top
  again while it is still there. If a rebuild removes the top row, show the first row after it that
  remains, else the last one before it. A list at its very top stays there, so rows that came above show. A new
  view starts at its top. The Library's Back keeps the place with the entry. Rows that get another height keep
  the same row at the top. `forget` shows the start again, for a new order. A page gives the part its rows’ ids
  and keeps no scroll of its own. `measured` with `rebuilt` keeps the place through a fold. An indexed
  list can give `rebuilt_by` the new position of the old top row and, if needed, its neighbours.
  Use `regrouped_by` when a group can get a new first member. In Things to check, follow the row that
  keeps the most notes from the old row. If two rows keep the same number, prefer the one nearest
  the old row in that section, then the earlier note. This keeps an edit and its Undo from moving the view.
  The window keeps 256 places. The least recently used leaves first.

### Key lists

Every list of a page uses `kit::Keys`: one Tab stop, one active row, and the same keys everywhere. F1
shows them. A page keeps no second active row or scroll for such a list.

- Put the Tab stop on the named option or tree item. The screen reader follows the row with the bright
  frame, then the command in an open menu. Escape returns to the row. While the search has the keyboard,
  the screen reader stays on the field.
- Give `Keys` a `Row` or a `list::Item`. When a tooltip or a drop target surrounds the row, use
  `Row::wrap` to keep the name and the control together. Use `Item::custom` for a row of controls
  with no `Row` and `Item::heading` for a heading or message the arrows skip. The list keeps room
  for the keyboard bar on every custom row so the words stay in place as the keyboard moves.
  Use `list::control_row` for the same inset on a stand-alone row with a selection bar.
- Up, Down, Page Up, Page Down, Home and End move the active row into view. When the reader is beside
  the list, it shows that row after a pause of 100 ms. Steps less than 100 ms apart skip the rows
  in between. Keep the chosen object’s ID through the pause, even when a search moves it to another row.
  The list keeps the keyboard. Enter opens the row and goes into the reader, also when its text is too short
  to scroll. Escape that nothing else takes goes back to the row, from the reader and from a search in it
  (`pane_step::list_home`). Space usually opens the row and stays in the list. When the reader takes
  the place of the list, wait for Enter or Space to open it.
  Use `open_words` to say what the row does in F1. If the row opens an entry and a box chooses it,
  give the box its own words and action with `toggle_on_space`. Space then changes the choice,
  including just after Tab. Enter still opens the entry. In a search field Space types a space.
  Shift+F10, the Menu key or a right-click opens its commands. In a list whose object has the command,
  F2 renames, Delete removes, Ctrl+C copies the link, Alt+Up and Alt+Down move the row, and Ctrl+Enter
  does the alternate act. When the command is blocked, its key shows the reason until the next key.
  For a blocked move, wrap the reason in the right half without moving the list. For other commands,
  a measured row grows to hold the reason below its contents, clear of the next row. A fixed row shows a hint. Ctrl+click or a middle click opens the object in Lookup when it has that
  command. Without it, Ctrl+click is a click. A link in a row takes the press itself, including Ctrl+click and middle click. In a tree, Left and
  Right fold and unfold, or go to the parent or the first child.
- From the list's search field, Up, Down, Page Up and Page Down move as in the list. Hold an arrow to
  move several rows. Enter opens the row and leaves the keyboard in the search field. Release Enter
  before pressing it to open again, even if the first press moved the keyboard. Only the Menu key and
  Ctrl+Enter reach the row's commands. The other keys edit the words.
- When a search runs beside the frame, the old rows stay until the new ones come. Enter is for the words: give
  `.keeps_enter(f)`, keep the key, and open the best match when its rows come. Other words end it. A click, or
  Enter after an arrow key, opens the row that the DM chose at once, and that object stays open.
- The active row follows its object. When rows move after a fold or a sync, the keyboard stays on the
  object and the list does not scroll. If it goes, take the next object or the last one left.
  When the open object goes and the page opens the next one, a row that the DM chose stays active.
  `Keys::new` asks for the key of each row: an id, a path, or words with their number among equal words. A key
  such as `row-3` belongs to the place, and Enter then takes another object. In the tests a list with such keys
  stops when a row moves and its key does not. The check uses the accessible name of the row. It
  requires a name for every object. It cannot tell two objects with the same name apart.
  A row with no object, such as a heading, is not a stop.
- When the keyboard comes to a list, or another action opens a different object, the open object becomes
  active if the list includes it. Otherwise the active row stays. A press or key in the list, a move, an insertion or an Undo that
  names a row takes priority. The list brings the active row into view. When no row is active, Tab reveals the
  first drawn object without opening it. A row already fully in view stays put.
- One bright frame shows at a time. While the keyboard is in the search field, the field has the frame, and the
  row that Enter opens has the selected fill with a bar in the focus colour.
- The row with the ring takes Enter and Delete. A press and an arrow put the ring on their row, and the mark stays on
  the open object. The page's `act` answers `false` when it refuses the pressed row (another form keeps its unsaved
  values, or the file cannot be read). On refusal the open object gets the ring and comes into view if the list shows it.
  Otherwise the ring stays on the pressed row. A press on the open object is no refusal, also with unsaved values.
- `.start_at(id)` names the open object: the keyboard enters the list there, and a refused press goes back there.
  Give it the object that the pane shows, from the condition that the pane uses. With
  `.with_reader(beside, may_leave)`, mark the reader's controls with `pane_step::reader`. When a draft
  keeps the reader, show the reason, leave the draft open and keep the ring on the row the arrow chose.
  Check the reader even when another pane covers it. Name the hidden note and let the DM open it again.
  `.opens_as_it_moves(total, f)` opens each row that the keys reach at once. Use `suggest` for a ranked default and `replace_results` when the source
  restores the chosen row from new results. A resize that changes the column count keeps the active row in view.
- F2 and **Rename…** go to the row’s name. Use `RowCommand::rename` with the page’s editor.
  The usual save and conflict rules apply.
  Use `RowCommand::copy` for a ready link and `OpenFile::commands` to put **Edit in Obsidian** and **Show file**
  together for a local note. A session with conflicting copies has no single file to open.
- `Keys::commands` gives every object a menu, `.menus_on(|id| ..)` only some, and `.no_menus()` none.
- `Keys::choose` is the press of a row that shows its details beside the list. One click chooses the row and a
  double click acts as Enter.
  A list without `commands` has no menu. One target decides which rows have the button and which
  object receives the command.
- `Keys::row_buttons(row, buttons, cx)` holds the buttons that a row draws itself, such as those of the Encounters
  list. A press on one chooses its row, as a right click does, and is not a press on the row.
- `Row::bind(&keys, at, view)` gives a custom row the list's focus and one action for click and Enter.
- Copy link shows `Copied` at the row's end for two seconds. Use `kit::Copied` with `Button::copied(bool)`
  for a button. The button keeps its name and reserves the wider label, so nothing beside it moves.

### Status, HP and facts

- A status is an icon, a word and a colour. `Recording` paints only its record icon in the `recording`
  token, and its words and time in the text colour. A status link opens where the DM can act. A
  status that wraps starts every line after the first at the word, never under the icon.
- A slot for a value that changes in place is as wide as its widest example or its widest status. A wider
  value is cut with an ellipsis. It never pushes the next control.
- A stat tile is a sentence-case muted `Small` label over a large value, with no box.
- HP has fixed slots and a separate temporary HP. Every displayed HP fraction is compact (`62/62`),
  through one formatter (`design::fraction`). Stored text and service payloads keep their format.
- Headings add their own space: `L` (`XL` for a serif `Section` and a `Name`) from the item before, none
  when first in their column, and `XS` under them, so a heading belongs to what follows. In a row a
  heading adds none. `Group` uses sentence case with a muted nonzero count and no rule. Serif `Section`
  headings belong to readers and stat blocks. `Name` is a sheet's own name in `Display` type beside its
  picture. A heading for a state starts with the icon and is all in the state's colour.
- Space between two things is one step of the scale (`XS` to `XXL`). A reader's
  block quote is set in by `L` for each level. The default indent for a tree with fold buttons is `M` per level.
  In a narrow pane, use `S` or `XS` for the whole tree to keep room for names and draft marks.
  Compact inventory groups and other outlines use `S`. Stop indenting after six levels.
- `design::count` writes `1 entry` and `2,108 entries`; zero gives no
  text, and empty unit words give only the number.

### Link cards

A link to an object, and a row of a search result, shows a card with the object's facts.

- The card comes after the pointer rests on the link, or the link has the keyboard, for half a second. One
  card shows at a time. An open menu, an inactive window or a link that is not drawn ends it.
- The first line has the name in `Strong` and the kind in muted `Small`. A creature's facts share one
  line. Other kinds have one fact on each line, then the first line of the words. This card is at most
  `TOOLTIP_WIDTH` wide.
- A spell's card is a small reader up to `READER_MEASURE`. It holds what a press does (`Press the name to
  read the spell.`), the roll, the facts and the whole description. The pointer can go from the link into
  the card. The wheel scrolls the card while the pointer is over it, and the page while the pointer is over
  the link. Page Up and Page Down scroll it from the keyboard. Escape or a press outside hides it.
- A missing or ambiguous link says so in its card. An editable one also names the way to repair it, and
  only such a card names a menu.
- A click on a link opens the object here. Ctrl+click or a middle click opens it beside the page, in Lookup,
  and never replaces what is open. When several notes match the link, Lookup shows the choices.
  In a pin on the DM screen, Ctrl+click makes a new tab.
- After a plain click in World, the choices among several notes come in the fixed area under the note, where
  its results are. The keyboard goes to the first choice. Escape or Cancel closes them and returns to
  the link, or to the words when the DM was writing.

### Columns and side panels

- The rail, page lists and panels have a splitter on their inner edge: a band `SPLITTER_WIDTH` (10 px)
  wide, as tall as the column. Tab gives it focus, shown by an accent line. Left and Right move its edge by
  `L`. Home or a double-click restores the natural width, which follows the window again. The width stays
  across restarts. A blocked drag or arrow keeps the previous setting, including automatic width.
  Give each splitter an accessible name (`Resize Lookup column`) and show its keys on hover. A column keeps
  the page's room (`page_keeps`).
- Lookup, Trackers and Notes use one saved splitter width. A menu or dialog takes Escape
  first. Give the active field and then its form Escape before closing a side panel.
  In the reader of a note, Escape ends the edit that has the keyboard (the text, the Log line), then closes the
  form around it, then the panel. Ctrl+S saves the text there, or saves and closes the form. Both keys ask
  `keyboard` in `src/gui/pages/world/reader.rs` where the keyboard is.
  The Encounters editors give Lookup a smaller default when it shares the page with creature search.
  Beside a session draft, size Lookup from the space left after the rail. Keep that width when the left
  panel opens or closes. A saved width takes precedence.
- A pane that can hold an action at its text edge keeps a gutter at least `L` wide, so the target never
  reaches a column splitter.

### Panes and footers

When a form or a panel closes, the kit returns the keyboard to the control that opened it if
it is still visible. Preserve a deliberate move to another control. A pointer press can move focus
before it opens a field. In that case, return to the note being edited in that pane.
Following a link in a World note gives the destination text the keyboard. A Session
reference opens beside the draft without leaving the draft. Back, Forward and page
shortcuts restore the last control for that note in this window and campaign.

Use `kit::status::page_notice` for a file warning, refused pin or session banner below the page.
It has a raised background, a hairline above it, `M` at the sides and `XS` above and below.

- A refusal, question or file notice stays in its pane's footer (`Pane::messages`), one
  footer for each pane. A page whose body cannot show draws its message as the page's content, at the
  empty-state place. The footer is absent when it holds nothing.
- The body's top never moves. The footer sits under short content, else at the pane's bottom. It takes at
  most half the pane, under a hairline, and then scrolls inside. A foldable repair section
  (`Pane::review`) comes first in it. Folding it gives the room back to the body. A comparison
  (`Pane::compared`) stands under the messages, in the room that they leave and in at most 30 % of the window.
  Then only the comparison scrolls. In a low pane it keeps its head and one line, and scrolls together with
  the messages. As it opens, a sentence of two lines and its first row of buttons stay in view.
- The footer is one focusable group of results. Tab reaches each control in it, scrolled into view. The
  arrows, Page Up, Page Down and the wheel scroll it.
- A control that a key moves the keyboard to scrolls whole into view above the footer. Nothing moves while
  the pointer presses, and the DM's own wheel is never pulled back.
- A press on a splitter or a scroll lane belongs to that control.
- A header that must not scroll is drawn before the pane (`Pane::header`).

### Messages and results

**Who and what first.** A message's words start with the thing it is about and what happened to it
(`Sable Harrowgate’s sheet did not take the long rest: …`), so a line that a small footer cuts still says
them. A group is counted (`5 sheets`). Name only the items that need the DM's act.

**Tone.** `kit::Message` has one of four tones, and the tone comes from what happened. A finished change
with an Undo is a success. A finished change without one is information. A refused act, and what an act
will cost, is a warning. A file or folder that Splat cannot read or write is an error.

**Words.** Write sentences. A result says what was done, in the past tense (`Removed “Ash”.`), and only
after it was done. A refusal says what did not happen, why, and one next step when the DM has one. The
words for a file, folder or program that the system refuses have one owner,
`splat_content::file_fault`: what Splat could not do, the file, the cause and the recovery. It names an
absolute path by its file name, so no computer path reaches a campaign file. The design lint finds a file
error turned straight into words (`raw-io-error`). Curly quotation marks go around the name of a thing,
and an apostrophe is curly too (`straight-apostrophe`). File content, such as YAML and a prompt for a
model, keeps straight marks.

**Results.** Say what changed when there is an Undo or the change is out of view. Name the object.
Keep each step in its owner's `design::acts::Acts`. Pass the visible acts to `kit::acts`. It returns
refusals, warnings and questions for the pane. A refusal ends at the next act, at an Undo, or when the pane
opens another object (`Acts::open`). Use `warn` for an uncertain result and `ask` for a
decision. They stay with their object until the DM acts on them or dismisses them.
After a refused Undo, report that Undo failed and why. When a key asks, scroll the message into view with its retry button. Label the original message as an earlier result.
A result can offer other actions, such as `Update N links`. The one that takes something away is
`offer_removal`: it stands last and in red.
A result that leads to the next steps of the evening stays at the foot of its page too (`Acts::ask_next`), in a
place of its own, so it covers no control. A step leaves it when the DM took it. The result goes with its last
step, with its close button or with `Acts::settle`. Its Undo then stands under **Recent actions**.
When an action changes only some files, keep the warning about the others beside the object.
Show the completed part and its Undo in the window as usual.

The window shows the newest completed action inside the page.
It takes no space from a note, list or grid, and a page never moves when it comes or goes.
When the fixed header has a blank `SaveBar::reason_line`, `kit::results` puts a short result there.
When **Events** and the note share a single column with no other panel, the empty line beside **Events** can also show a short result. Details and **Last time** take precedence. A reason or action takes that space first. A result at the foot stays there while a notice clears.
After Undo, the next short result can use the header again when the DM clicks outside the message.
An expanded list or a result too long for that line stays in place on that click.
The first save of a new encounter shows a creation result. Leaving the editor hides that
result and keeps **Undo create** in **Recent actions**. Saving an existing encounter
or a group adds no such action.
Returning to **Events** after adding rewards puts away the confirmation for that session.
**Recent actions** keeps the full name and Undo. For a journey, leave the table, rolls and the next
field clear. Use the list column alongside Timeline details. In Events, leave room beside the journey
when the form has a full reading measure and a menu width is free. Use the end of that space even
when it stops above the page foot. Keep the heading, menu and duration visible.
When F5 leaves a folder draft open, show its field, hint, save state and actions together.
In World, use the space below a short note before covering the list of names. If Undo restores a
longer note, keep the result in that column under the pointer. Fit it beside Connections. If the
end of the note is near, scroll it clear of the result. Leave a long note at the reading position.
When Recordings or Events stand alone beside the draft, use the foot of the draft to leave the rows clear.
In Packages, wrap the result of a campaign file repair in the package column to leave the entries clear.
When Tab reaches Process, bring the recipients and Preview into view together. On the DM screen,
use empty space beside Trackers in Lookup. When there is room above all the tiles, allow for the
expanded list there before the DM reaches for the older actions, even for a single low tile.
When the pressed tile extends to the bottom of the result, the list can unfold back over
that press inside the tile. Keep the same bottom edge as it opens.
Elsewhere, and for a result too large for that line, `place` in `kit::results` puts it above the footer and
scroll bar. It starts where the last one stood at the foot of the page, and goes above each thing that it
would cover, if the page has the room. Such a thing is the control
that the DM pressed or reached with a key, a new tile, or a row of tools.
Use `kit::results::keep_clear` for content that scrolls, including the tools of a tile. Once the pointer
moves or the wheel turns, such content passes under the result so the DM can reach it.
Use `kit::results::keep_tools_clear` for a fixed row, such as the save state and tools under a note.
The result stays above that row even when a refusal below it gains a line after the pointer moves.
The messages at the foot have `kit::results::keep_messages_clear`, and `kit::panes::message_footer`
puts it on them. A row of a menu goes with its menu, so its message comes at the usual place.
One function, `meets`, gives the gap of `S` below the
message, for its place and for its end. A page or
a list that scrolls has room below its last row while the message is there, so each row can go clear
of it. On the Timeline and in Events, `kit::results::follow_row` checks the requested row once
more after the result has its height. Include the second line. A new press or scroll cancels the request.
A list keeps a row that the DM pressed under the pointer. A row that an Undo in the message shows, and
a row in a list that got another height, come into view. A press beside the buttons of the message closes it and reaches nothing under it. What Ctrl+Z says, such
as `Nothing more to undo.`, comes at the same place. When an act adds
words to a note, they come into view above the message, if the note has the room. Put Undo after the words, then
**N older**, with the close
button at the right edge. A newer result replaces it. **N older** opens the earlier actions that
still apply here until the DM closes them, with each Undo at one right edge and the other actions on a line below the words. A success
has its icon and no bar: the bar is for what needs the DM. The message closes after about eight seconds unless the pointer or keyboard is on it.
It closes when a new message of a pane would lie under it or in its gap, also a warning, and when the DM moves the caret under it.
Only the reason of a refused Undo leaves it open: then it goes above the reason. After its Undo the next older one
comes in its place, also when the Undo took the keyboard away. That Undo is then complete: a later message closes
the older one too.
A press of the pointer in the message or on **Recent actions** leaves the keyboard where it was,
and the button shows the press.
Returning to a note does not replay its message. Closing the message leaves Ctrl+Z available.
**Recent actions** above Lookup in the rail reopens actions for the objects in view. This includes actions with
no keyboard equivalent, such as taking back the file of a pasted picture.

**Undo.** The button says `Undo`. Its name and hint give the full action, such as `Undo delete Ash Wolf`.
A button takes back its named step. Ctrl+Shift+Z restores that step, if it supports Redo. Ctrl+Z
takes back the newest change that still applies. A scene task names its scene. Check that one scene
and one task still match. On the DM screen, ask before Undo or Redo unless a Current section
tile shows the whole checkbox or the named Undo is visible. A refused or locked step leaves the key order. Give the reason.
After separating a copy or using notes as sessions, show a refused Undo or Redo on the Session page
or in the Notes panel. If both are hidden, show the reason on the current page, even for a late reply.
A refused Undo keeps its button while a retry can help. If the page or panel shows that refusal,
omit the keyboard notice. Check the result ID on the draw after the key press. The DM screen
can show a refusal in its footer even when the grid has no control for the change.
If a tracker entry is missing from a readable
ledger, end just that step (`Acts::forget`) and direct the DM to the history. A refused Redo normally leaves only the reason.
Check the object, dependencies and drafts before writing. Keep later words. An action with no Undo asks first.

When Undo takes the DM’s words out of a file, keep them with that step. After a refused Redo,
**Recent actions** offers **Copy text** on any page, even if the file is missing or the DM dismissed the reason.
The button’s spoken name starts with **Copy text** and includes the same action and excerpt or note name as its row.
When a retry is possible, name Redo once in the repair advice, even when system details follow.
If the original object is gone for good, call `Acts::object_gone` to end retries and keep the copy.
In both cases explain where to copy the text. A refusal has its own
result ID so the window can tell when the page already shows it.
Pass a recovery choice to `Acts::swap` or `swap_at` with the action. Use `Redo::NoWords` only when
Undo leaves no words to recover, for example when the answer returns to a draft. Use `Redo::copy`
for a saved field value whose action ends on refusal. Give it the saved title alone, or every added
loot line with its quantity and links. Use `Redo::retry` when the same step can check its target again.
For one or more whole notes use `Redo::Note` so the result names the note without showing the file
header. For a retry that needs a live owner use `Redo::Text` with `RedoWords::RetryWhile`. If the
words can change after the act, choose `Redo::OnUndo` and give `keep_redo_at` the original ticket
and the words that Undo removes. After all
ordinary Redos, Ctrl+Shift+Z retries these steps in order of refusal. A second refusal puts that
step last. A retry makes all the original checks. Restoring a file alone submits nothing. Success,
a new action, or leaving the campaign ends the offer.

A later edit in the same paragraph, row or property stops the step. Keep each entry under its
heading, each list row with its children and each property with all its lines. If the place is
unclear or the block directly above the change has changed, leave the note alone and say why.
Read the result again before writing. No other words may change their row, paragraph or section.
Use `file_act::put_back` to prepare the text. Check every file before writing the batch.

**Ctrl+Z** takes back the latest action across all pages. **Ctrl+Shift+Z** restores the last step
taken back, in its original place. Only a new action ends Redo. For a hidden change, press once
to see the action and page, then again to act. The second press must name the same change in the same
direction. Other input cancels the choice. After a refused step, the key goes on to another one. It
names it and asks in the same way, also when the page shows it. When it met the lock of the list of campaigns
(`leave_for_list`), it goes past that step and the older ones of that list until the list is open again. A newer
one says again why it stays. A refused step can be
tried again when no other step is left, until an edit ends it. From a form that can take the
place of the page (`pane_step::page_form`, or `saved_page_form` for a saved character), the first press
always names the action and asks. The Undo of a start of play ends play, so the key asks for it on each page.
For an inventory count or package Apply, the second press also opens the page to show the reply. A plan shows
the steps of its own session.
Other input cancels the choice. Holding the key acts once. A document and a Find field keep their own
keys. A note editor keeps them from its first edit on, also when all its edits are taken back. A note with no
edits passes both keys on (`Snapshot::steps`), for example after the page gave it another name.
It uses the page’s order, including a retry after the ordinary steps run out. From there the
first press always names the action and asks the DM to press again, also when the page shows it. With no action
left the note says nothing. After **Prep** and **End play** the keys act as on the page until the first edit of
the note (`note::act_first`). Beside a running fight it keeps both keys always. A text field of one line shares them: the key takes what the DM did
last, the last edit of the field or an act after it (`SplatRoot::edit_is_newer`). An act that Splat makes by itself
while the DM types, such as the reply of a sync, has its place before the last letter (`ResultOrder::letter`), also
after the wheel or a move of the caret (`ResultOrder::input`). A file that the DM drops is an act of the DM. After
newer letters in another visible field or note, the first press names the act and asks once for those letters.
Closing a search leaves the edits of the other fields in their order. A hidden note counts again when it returns with its history. An act that came after those
letters, such as their save, goes at once. An Undo in a field makes no new letters. The words and the keyboard
stay in the field when the key takes the act. Each edit has a place among the acts (`Edits` in `kit::field`).
An arrow key that steps a date is an edit (`TextField::keys_edit`). After its edits are stepped back, the field still keeps the key from older acts. When Enter or leaving the field puts its value in the shared
history, or the app writes other words in it, the edits of the field end (`FieldState::end_edits`). A field
with no edits passes both keys on, for example the title that takes the keyboard after **Start Day**. On Run, a running fight
has both keys to itself while the keyboard is in the roster, the dock or Amount. In the panel beside it
(Lookup, Trackers, Notes), in setup, after the fight and from the strip, its steps take their place
among all changes. The strip shows only the turn it can undo. A dialog takes neither key.

When the shared history has no step in that direction, `kit::undo_key` shows `Nothing more to undo.`
or `Nothing more to redo.` The message leaves the keyboard in place. A page with no steps of its
own still checks the shared history for a change elsewhere. When a count edit stops keyboard Undo
in the encounter or group editor, point to the earlier action’s Undo button if it is visible.

`Keyboard::of` in `kit::undo_key` is the one reader of where the keyboard is, and `Keyboard::taker` says who
takes the key there. Add a place to that enum and to its table test, not a condition elsewhere. Each act tells
`ResultOrder::step` whether it has an Undo (`HasUndo`). In every GUI test, Ctrl+Z straight after an act must take
or name that act, and a store in the table must have it (`harness/undo.rs`). That check skips an act that the test
makes from inside the app, a press in a dialog, an editor or the find bar, an act of another store while the
keyboard is in the fight, and a window with one part in it. Give those a test of their own.

Call `Acts::swap` after a change. Capture the object, its old value and the expected new value.
The closure checks and swaps the values on success. Use the same closure in both directions.
Register each store and its page in `kit::undo_key`. Each keeps up to 100 steps until the campaign
changes or closes. A delayed write ends Redo at the press. Keep the same ticket for its reply.
Use `Acts::wait` and `Acts::answered` for an Undo that must wait for a reply.
During conversion the one-way actions have no Redo. Those recorded by `done`
end on `changed`. A `checked` action checks its own saved values and can follow another on the same object.

**Choices.** Put safe choices first, with `S` between them. Put the one that loses something last, in red,
with `L` before it. On each new line, align the frame or the words of a quiet button with the message text.
A message has at most one losing choice. A choice names the object when two could be meant.
Explain what a choice does or why it is blocked on a line at the message text. Keep this information
visible without a hover. A write that has no Undo asks in a menu with `You cannot undo this.`, **Cancel**
and **Replace file**.

**A file that does not parse.** Each page says the same sentence with the line:
`<file>: The properties at the top of this note cannot be read (line 4).` (`unread_properties`), with
**Edit in Obsidian** and **Show file** beside it (`OpenFile::links`). Do not say that the file is missing from a
list: a list can still show the last version that Splat read.

**Values Splat cannot write back.** Splat changes only the lines of a value that it needs, and a YAML
comment stays where it is. Splat refuses a change that it cannot write without loss (a comment inside the
part that changes, a Status it cannot read), and says why. The DM edits it in Obsidian. One owner writes
all YAML: `content::yaml`.

**Work once per change.** `Memo`, `Revised` and `Revision` (`design::memo`) keep a value that costs work. A
key holds only revisions, and a revision advances only when the value changed. An address, a frame count or
an input is not a key.

### The run's lines

- The run's first line holds the current turn's name, the round and `Next turn`. The name gives way first:
  a smaller size, then a cut name with no `’s turn`. Its hover has the whole words. The key `Ctrl+Enter`
  shows when the header is wide enough, also beside a panel. The next name stands beside the turn
  or below it. The turn's reminders are on the tools line.
- On other pages, the run strip shows the encounter, the state, the current and the next turn. The turn
  colours mark both names. Reminders show on a button that opens the full list. Actions stay whole, and
  names shorten. The strip's Undo says `Undo turn`.
- The Add strip of **Events** keeps Fight, Group, Scene and Rest beside Add. The `More to add` menu holds Day,
  Travel and Major event. In a narrow pane the buttons drop their icons and keep their words.
  When the line is still too narrow, put Add above the choices. Use the space above and below the strip
  for this extra line so the draft keeps its height.

### Other parts

- **Drag** (`kit::drag`) is always a second way: every drop calls the same function as a key path or a
  menu item. A thing that cannot go shows no grab cursor and starts no drag, and its hover or name says
  why. During a transfer, a `drag::Ghost` shows its icon and name beside the pointer. When the
  object itself moves, `drag::in_place` leaves the pointer clear. While a drag that can land is held over a target, a `Mark`
  shows where: an outline, or an accent line above or below. A mark takes no room, so no row moves. Any
  other release does nothing, unless the target gives a reason. Escape ends the drag.
- An entry of a list (a Library row, a Lookup result) drags as itself (`drag::Entry`): its folder, its
  file, its id and a heading, never its name. A note editor takes it and writes its link at the release
  point, as one Undo step, and keeps the selected words. When no link can go there, a warning says why. An
  encounter's or group's roster takes a creature that its Add list offers, and adds it by that Add.
  A canvas takes a World note and puts its card at the pointer ([Canvases](#canvases)).
  Anything else does not land, and the footer says why. The key paths are the link picker (`[[`), the
  Add search and **Add to canvas**.
- **Image viewer.** It shows an image over a rail-coloured backdrop, with its name and Close (Esc). Fit (0)
  shows the whole image at up to its original size, 100% (1) shows the details, and the wheel or + and −
  zoom from Fit to 800%. A step is disabled at its limit. Drag and the arrow keys pan only when the
  picture overflows. Close returns the keyboard to the picture. Until the image loads, Close is the only
  action. If the file is unreadable, name it and tell the DM to press Esc, repair the file and press F5.
- **Find** (`kit::find`, Ctrl+F) acts where the keyboard is. Each text view draws its `FindBar` above its
  scroll area. Each Session editor puts it at the foot of its own pane. The Library toolbar and the Lookup
  search row give their place to it, and come back when it closes. The bar wraps in a narrow pane.
  - A selection on one line becomes the search text, and Find starts at that place.
  - Give matches and marked passages a solid `found` ground and a 1 px amber line below.
    When a match overlaps a passage, use a 2 px line below and turn each end up to 4 px.
    For the current match, use a straight 2 px line below and a 1 px line above.
    Leave blank lines in a passage clear. A selection
    shows each selected line break. Keep the text and link colours. Draw the passage first,
    then the matches, the selection and the letters, in that order.
  - Enter goes to the next match and Shift+Enter to the previous one. The count says `3 of 12` or `No
    matches`. **Find options** holds **Match case** and **Whole word**, for Find and Replace. Its button
    is marked while one is on.
  - **Edit match** (Ctrl+Enter) closes Find and selects the match in the note.
  - Find searches the words that the document shows, also in a closed callout, a folded section, an
    embedded note, a closed quiet section, and a closed spell or item of a character. The match opens its
    part, and the part closes when Find goes on, or when the DM closes it. In a World note and a party
    member it also has the title and the values under it. It skips comments and hidden targets. In Source it
    searches the Markdown. The current match keeps its place when the words before it change. All of
    it comes into view: a third of the way down in a note, and by the shortest scroll in a reader of
    facts. There a label and its value are one text for Find.
  - Escape closes the bar. When Find opened from a note, it selects the match there, as Ctrl+Enter does.
    With no match, a match that is read only, or Find opened from another control, the keyboard goes back to
    where it was. The bar keeps its words for the next time.
  - With the keyboard on no text, Ctrl+F opens the bar of the text the DM last pressed in, else the search
    field of that part of the window. While a raised layer is open, it acts only in the layer.
- **Replace** (Ctrl+H) adds a second row for text that the DM can edit: `Replace with`, `Replace` and
  `Replace all` (Ctrl+Alt+Enter). Enter in `Replace with` replaces the match and goes on, also to the next
  part of the note. At the end it stops until the next Enter.
  - Without a match, keep both replacement buttons in place and unavailable. Their hints say `Find a match first.`
  - All the changes of one press are one Undo step in the note.
  - Replace looks in the text only, and not in the title or the values. When it opens, the current match
    stays if it is in the text. Else the first match there becomes the current one. It comes into view.
  - In a reader without a text to change, Ctrl+H does nothing.
  - Replace changes only a match that is one exact run of the Markdown. It skips a match across a mark, a
    protected link target, and a replacement that would split a table cell. The bar says how many it
    skipped, and how many are read-only. Edit those in Source.
  - When the words changed since the bar drew them, Replace changes nothing and says so.
  - The compared session has Find only.

### Known gaps

The app does not yet meet these rules:

- Find skips the related links of a World note and an embed’s `From` label. It also skips the title of a
  rules entry (a creature, a spell or an item) in Library and Lookup. On the DM screen, only
  Current scene, a pinned section, a pinned entry and Lookup have a find bar.
- A roll table, an inventory table or a table without a reliable source map opens whole in `Mono`.
- On a soft wrap, Up and Down can land one stop away from the position a plain text field would choose.

### General rules

A whole empty page offers a first action. When several actions can start the page, show the most useful one
first and put the others in a menu. For an empty search, name the missing kind and offer a next step that can
change the result. An empty section inside a list page has one muted line below its heading, with no zero
count and no full empty state. Tabs and page headers omit zero counts too.

Form labels are muted `Small` in sentence case. Use `Group` for group headings and `Label` capitals for
compact captions and columns. A heading over one input is a field label. When `Group notes` or `Read-aloud
and notes` starts a separate column, its label becomes the section heading. Save writes the encounter or
group with its notes. Until then the notes stay in the local draft.

**File links.** Below a reader's title, in a footer and under a warning, `kit::OpenFile` offers `Edit in
Obsidian` and `Show file`. The hint is the whole path, and the accessible name in a footer names the file. A
warning names the row or the line, and the links after it name the file, so the path stands once. Splat
checks the file when the DM presses the link. When the file is gone, a warning at the bottom of the window
says so and names the path. Its `×` closes it, and the next file link replaces it.

**Closing the window.** The close button and Ctrl+Q save pending notes and [local drafts](#keeping-a-draft)
first. Splat then closes without a question when nothing can be lost and nothing needs a decision. Else one
dialog lists the work:

- Each row names the object, its place and what would happen. Its link opens the editor. Advice that several
  rows share stands once above them.
- `Go back` has the keyboard first. It opens the first named form, and its accessible name says which one and
  where. Escape keeps the page, with the keyboard in the control the DM came from. With no form to finish,
  `Go back` does the same.
- `Save and close` shows only when every row can save, by each editor's own check. A pasted API key can, unless
  it replaces a saved one. The window then waits for the password manager (`Closing after the save`) and stays
  open when the key was not taken. After a save that failed in part, the dialog names what was saved.
- `Close without saving` shows, in red, only for a real loss. A running operation gives `Stop and close`
  and says what it keeps. Otherwise the last choice is `Close now`.
- When a file write fails, Splat checks that the local copy holds the current edit. Then the edit is safe and
  needs no row. If the copy is missing, old or unreadable, the edit stays in the dialog.
- Closing never presses Create or Add for the DM. Unsent sheet changes stay on this computer, and Splat asks
  before it sends them.
- During a package Apply, the dialog says `Closing after Apply` and offers `Stay open`. If Apply fails or
  leaves a warning, the window stays open on Packages. While old notes become sessions, or go back, the
  dialog says `Closing after the save`. If a note was not changed, the window stays open on Session.

**The campaign switcher.** It is two `Small` lines high in the rail, and its menu extends over the page. Each
campaign is one line. When two names are equal, the shortest folder suffix that tells them apart follows the
name (`Quiet Harbor · quiet-harbor`). A rule and then `Close campaign` and `Add campaign` follow the campaigns.

- Text that Splat saves by itself never locks the switcher. A press on another campaign saves it first. The
  same press copies unfinished session details, scenes, characters, encounters, groups, packages and entries to
  the [local draft](#keeping-a-draft), where they wait for the return of their campaign. With no campaign open,
  the forms of the Library wait until no campaign is open again.
- When that save or copy fails, for example after an outside change, the campaign stays. The menu opens again
  with the reason and the work to finish. Settings gives the reason above its list of campaigns.
- A lock is for a decision: an open fight, a recording, a running operation, an edit of a Library source, a
  repair, a generated NPC, changed run or folder settings, a World field or Log line that waits for
  Save, or a file that took no save. Under the campaigns the menu gives the reason and the work that causes it.
- After a failed switch the current campaign stays open and its row says `Still open`. The rail says `Switch
  failed`, gives both names in the reason, and opens Campaigns and account in Settings.

**The last place.** Each campaign keeps its last place on this computer: the page, its tab, view and layout,
and the open World note, session, encounter or group, Library entry, event or sheet. When the DM opens a
campaign from another campaign or from Settings, it opens there. A campaign that opens with a result of its own
(a removed campaign, its Undo, a linked folder) shows that result. At the start Splat opens the last campaign on
its last page. An item that is gone leaves the page, with no message. Text, searches and filters are not part
of a place.

**Back and Forward.** Two arrows beside Splat in the rail, Alt+Left and Alt+Right, and the mouse's side
buttons step through the places the DM visited in this window.

- A place is a page with its open World note and passage, session, saved encounter or group, run, Library
  entry and passage, event, sheet or inventory, or its World, Campaign, Settings or Encounters tab. The first
  note that opens in a World tab replaces the visit of the empty tab. The window records the place that it
  shows, so every way to move counts. Scrolling, moving the caret and a preview do not. One search in the Library is
  one visit while the DM types. Walking through a list with the keys is one visit.
  Back returns to the place before the walk. Forward returns to the last row the reader showed.
- A place in Party has the current member, and whether the DM opened the sheet. Back opens no sheet that the DM
  did not open: beside Lookup it brings back the list. When the member left the party, both are gone.
- A step opens its place as a link does. Unsaved work stays, and its page says why it holds. A place whose
  item is gone is skipped with no message. In World, a session, Templates and Encounters, the keyboard goes back
  to the field or the text that had it there, with the caret after the words of a field.
- A visit to the list of Encounters keeps its row by the object, so the menu says the name of now, and a deleted
  row has none. A step shows that row. When the list is the next stop from an editor, it shows what
  was open there instead.
- The hint names the destination, and the shortcut only where it acts: `Back to Canvases (Alt+Left)`. When a
  World note stays open, it names the tab. An arrow with nowhere to go is dim and
  says why. Right-click, Shift+F10 or the Menu key opens the visits in that direction, nearest first, under
  their pages. When two titles are equal, the row says where each one is. A Library visit to a heading
  names that heading before the source and folder.
- A jump keeps the skipped visits in the other direction. A new visit clears Forward. After a step, a page or row
  that Splat reveals belongs to that step until the next key or mouse press.
- Lookup keeps its own history. The keys step Lookup's while the keyboard is in Lookup, and the mouse's
  buttons while the pointer is over it. The arrows in the rail always step the window's.

World, Lookup and Library keep a reading position for each campaign, note and passage. Back restores the scroll
position and the selection in World and Lookup, or the scroll position and caret in Library.
Each canvas card keeps its own caret. The typing Undo of the last 32 edited World
notes stays after their editors close, and all readers of one note share it. When the file holds other words
on return, that history ends.

**Searches.** The Library, Lookup, World, **Add note** on a canvas, encounter search and loot ask one
function (`matching::shelf::Shelf`). `test_support/searches.rs` says what a DM types and what comes first; each
page checks its own rows. An entry must have every word, each in its name, its facts or its text. `Shelf::rank`
gives the order: the name as typed (exact, then its start, then a part of it), the words of the name in any
order, a whole word of a fact, then the text. Another form of a word (`wolves` for `wolf`) fits as the word does, just
after the name as typed and before a part of a longer word (`ogres` in `Progression`). Fewer words from the text come first. A spelling correction counts
only when nothing fits as typed, and there too a name comes before a text. Equal matches stand in this order:
campaign entries, book and package entries, then character sheet copies. A search for creatures puts a name
that holds the search anywhere (`wolf`: Werewolf) with the names that have it as a word. In Lookup, equal
matches put an entry before a session or an event, the newest session first, and the text of a book last. A
session has one row: the heading with its title has none. A result says its kind whole, and a long name gives way.
The words of a row are words that the DM reads: no id of a link, no comment, no code. A
short list ranks every match before it takes its first ones.

While a text search runs, Library and Lookup say `Searching…` and keep the name matches available. Wait for
the text results before showing a count or offering to widen an empty search.

**The Library's columns.** The sections column shows when the page has 900 px. On a narrower page the section
menu replaces it. With the side panel closed, the list aims to leave 280 px for a line of facts.
It widens for more facts up to 880 px (`LIST_MEASURE`), and gives its
reader the reading measure first. The DM can move each splitter, and a saved width waits until it fits again.

### The save row

`design::save::Save` says what is true of a draft: whether it changed, what is wrong with it, what Save waits
for, whether its file changed, and how the last Save went. It decides the state word, why Save waits, and
whether Save can run. `kit::SaveBar` draws it: the state word and quiet `Discard` at the left, and Save at the
right.

- One set of words covers every save state (`SaveWord`): `Changed on disk`, `Cannot save yet`, `Not saved`,
  `Edited`, `Unsaved`, `Saved` and `No changes`. `Edited` is muted: the note saves itself in a moment. The design lint finds them elsewhere (`save-words`). A line
  on another page that names its work keeps its subject (the rail's `Notes not saved`).
- Save waits, in this order, for the DM's choice about a changed file, for something outside the draft, for a
  change, and for a value that is wrong. The reason is on a line under the row. `No changes to save.` is only
  a hint. Where the fields stand directly below, `steady(true)` keeps the room of that line.
  For a full header, `reason_line(action)` returns the bar and a separate line with room for a button.
  Put it next to the name when the name has its own row, or below the header. Hover over a
  shortened reason to read it in full. When the roster and the finder share a row, the name above
  leaves at least a reader’s width and a gutter for the reason or a short result. Neither moves the name.
- `Cannot save yet` shows only for a draft with changes.
- With no changes, a form that closes shows `Cancel` in the place of `Discard`. So does a new form as Splat made it:
  `SaveBar::untouched` says `No changes`, and Save still works. When the file has changed, there is
  no Discard: the DM chooses a version.
- Save is primary only while it can run and has the keyboard shortcut. It then owns the primary over the
  page's other actions: while an encounter draft has changes, `Start fight` is secondary.
- For Library Markdown and encounter, group and creature notes, `Draft only` stands under `Unsaved`, because
  Save checks the whole object before it writes. The room for it stays.
- A discard leaves `Discarded the draft of “X”.` with `Undo discard of X`.
- A switch takes effect at once. Use a checkbox for a choice that takes effect with a Save or a start.

**Ctrl+S.** The root holds the only binding (`save-key` in the design lint). Put
`gui::pages::save::scope` on each form. The form with the keyboard owns the key, also when its Save must wait. With the keyboard on no form, the key saves the one form
that has changes, and nothing when there are several. A control in Notes or Lookup never saves a form on the
page behind it. The hint shows only where the key acts, and its room stays.

### How settings apply

In Settings and on the Campaign page, a setting changes when the DM presses its form's Save. The forms are a
list in [the registry](../src/unsaved/settings.rs): Rules and runs (`Save run settings`), the session, run,
encounter and group folders, and Recording and processing (`Save settings`). Each `SettingsForm` gives its ids,
its name, and the page and tab that hold it. The close dialog reads the same list.

- Rules and runs, and Recording keep a [local draft](#keeping-a-draft). The folders are short, so they keep
  none.
- Five settings apply at once and say so: the text size, which the DM sees at once, the touchpad's scrolling
  speed, which the DM feels while scrolling, the D&D Beyond link, the [choice of packages](#campaign), and the
  [name of a campaign](#campaigns). Each change of the last three has its own Undo.
- `Save settings` includes pasted API keys. Keep API keys and sign-in cookies out of local drafts and out of
  Undo. Discard asks first when it would lose a pasted key.
- Recording and processing use the saved settings, never the draft.

Save writes the Recording settings file (`session-processing.json`) only over the bytes that Splat read, and
keeps the fields that Splat does not know. When the file changed under unsaved settings, Splat merges nothing.
The DM chooses `Keep mine` or `Use the file’s words`, and `Compare changes` shows both versions in one dialog.
A file that does not parse stays as it is until it reads again or the DM chooses `Replace it with these
settings`. A file that is gone waits for `Make it again`. When the file cannot be written, no key changes, and
a pasted key waits in its field for another try.

## Keeping a draft

Protect what the DM would have to recreate. A single scene or a carefully rolled NPC can take more work
than a form with many fields. [What Splat keeps](unsaved-work.md) lists each kind of work and what the DM
still decides.

- **Files.** Session notes, campaign templates, World text, and event notes in **Events** and Timeline save to
  their files after 2 seconds without an edit, or within 10 seconds of the first unsaved edit, whichever
  comes first. More typing never resets the 10 seconds.
- **Work that waits for a decision.** Keep it in a draft on this computer, outside the campaign, also when it
  is incomplete or invalid. Save, Add, Create and Apply stay the DM's actions. A search, a dice expression
  and a short value that the DM can enter again in a moment need no draft.
- **New forms.** Escape returns to the control that opened the form, or to the list if the control is gone.
  Two forms open from another page: a new session, and the package form of Library. Their Escape, Cancel and
  Close go back to the page that asked (`Splat::show_form_on`), unless the DM went to a third page in between.
  The keyboard goes where Back puts it: on the control, or on the tile of the DM screen that had it. Create and
  Discard stay where their result shows. The encounter editor has its own way back, named in its header.
  An empty form leaves nothing. For a new campaign, encounter, group, character, session, Library entry or
  World note, the header of the page has the link `Unsaved <kind> <name>` after the title and its facts
  (`Header::held`). It moves nothing on the page when it comes or goes. For an encounter or a group it is a row
  of the list with **Show**. A press opens the same
  draft. **Discard** closes it and names the draft in the result. **Undo** or Ctrl+Z brings it back.
- **Restart.** A draft goes back to its own campaign and object. Recovery never saves a source, appends a
  line, runs a command or sends a sheet change. A submit or a discard ends only that draft.

**In the rail.** One muted line counts the work that waits for the DM: `1 draft`. Its menu has one row for each
object and its editor: the name of the work, then its page (`The Burning Bridge · Encounters`,
`Grey Ooze · Library`). Work with no name yet says what it is (`New entry · Library`), and a scene or a
canvas card gives its first words. The locked campaign switcher has the same rows. Two sessions with an unfinished scene are two rows.
When their first words match, start each row with the session name and show where the scenes differ.
Text that Splat saves by itself is
not in it: only its editor says `Saving…` and `Saved`. The line turns to the `unsaved` tone when a file took no
save or the draft file failed. Only a successful write of the file earns `Saved`.

- **A row opens its own work.** The press shows the DM's words, also when their field was closed.
  From the menu or close prompt, give a waiting Timeline draft its page keys. Another open
  form keeps its draft and gives way. A search or a tab that hides the object gives way too. A paused fight
  shows its row in Ready, where Resume is.
- If a changed file keeps the Library from opening another entry draft or the package form, show the
  changed entry and ask the DM to choose what to do with its file first. Both drafts stay in the menu.
- After a fight ends, each unfinished outcome, participant note, effect and new creature opens **Review draft**.
  Its row names the fight and any participant or new creature. After **Close fight**, the first words
  identify an outcome, note or effect. Show the creature’s name, source, side and entered values, even invalid ones.
  When the file is unavailable, also offer **Review draft** for an unfinished outcome.
  Say the file is unavailable and keep the fight ID. Show the title of the Timeline event
  if exactly one event has that ID.
  Copy, Discard and Undo leave the fight and its Log unchanged, even after a later fight or rest.
  If Undo takes the fight back to Setup, **Review draft** still opens the outcome. Once the
  fight starts again, the same row opens the field for editing.
- **Unfinished answers** opens **Tasks and questions** at the draft. When a draft's object or editor is not there, its row
  opens **Review draft** with the saved words, `Copy draft` and `Discard draft`. A discard keeps an Undo under
  **Discarded drafts**, which stays in the menu after the last draft goes. When the session folder
  cannot be read, explain why the Scene cannot open and offer only **Copy draft** and **Close**.
  When the session note is missing, name the Scene by its first words and the last known session
  name or file in Review, the discard result and Undo. Include the session ID to help find the file.
- `Draft not read` and `Draft not saved` open a panel with the campaign, the reason, `Copy path` and the next
  step. The advice for open work comes first. List the work that depends on the failed draft file.
  Explain what closing would stop only in the close prompt. Splat retries a failed write by itself.
  If the local copy is gone, stop the first campaign switch or ask before closing. Retry with
  the latest edits. Create the copy again only if the path is still empty.
- When this version cannot read the draft of a form, Splat keeps the text and names the form and the path.
  After the last visible edit ends, Splat still needs a copy of those words. It can recreate a missing
  draft file, but it must leave a replacement alone and warn before closing.
- A failed session note or template has its own line, which opens the same place as `Go back` in the close dialog.

**A discard** takes one press and leaves a result with Undo. Show it only for a draft with changes. It asks
first only when it would lose something that has no Undo, such as a pasted key.

**A changed file.** Saving stops, and nothing is written until the DM chooses. The warning names the thing:
`<name> changed on disk. Your draft is safe until you choose.` Session, World, Library, Encounters and
Timeline give the same choices:

- `Compare changes` comes first where the comparison can close. Then `Copy my draft` copies the whole draft, and
  `Use disk version` and `Overwrite with my draft` follow. Where one of the two has no Undo, the message says
  so, and that write asks in a menu, with Cancel first.
- After a choice in a note, the keyboard is back at the caret, in the editor that had it last.
- When the file is gone, the choices are to save the draft again or to discard it. When it moved, they name
  the new path. For an encounter, a group or a creature, a second file that claims the same identity is named
  above the choices.
- For a missing session note or template, name the original path. Saving a new file there gives a
  session a new ID. Offer **Copy my draft** and disable the new file action while the path is unavailable.
  **Discard** leaves the last saved text in the editor with **File missing** and Undo. It clears that
  draft from the rail, the local backup and the campaign lock. Undo or typing makes it pending again.
  Only offer to recreate the saved text in its editor when the path is available.
- When the file changes again before the DM chooses, the press changes nothing, and the new versions show.
- A session note, a template and World text give `Undo reload`. An encounter or a group gives `Undo discard`.
  Undo brings back the draft against the latest file and leaves the file alone. If the versions differ,
  show both again. Editing the note ends this Undo. Opening another template ends it for the old template.
- A session note or template also gives `Undo overwrite`, which puts back the exact bytes. An edit of the
  draft or a change to the words in the file ends that Undo.
- A fight whose file changed offers `Save as a new file` and, last and in red, `Replace the file with this
  fight`. The menu gives the keyboard to `Cancel` first. `Replace file` names the file again in the menu.
- Keep Record available, because audio has its own file.

**The comparison** (`kit::DraftComparison`) puts `Your draft` beside `In the file now`. It lines up equal lines,
marks the lines that differ, and leaves a hatched gap, named `No line`, where one side has none. It opens at
the first difference, with context above, and follows the draft as the DM types.

- The line above says how many lines differ and names the heading in the draft when there is one.
  A change to a note’s properties counts as a difference and has no heading. With several changes, `Change 1 of 3`
  stands between Previous and Next. `Copy change` copies one side of the change.
- Notes use the prose face, up to `READER_MEASURE` for each side. Sources use `Mono` and the available width.
- In a session note, a template and World text, `Compare changes` and `Hide comparison` open and close it, and
  the editor keeps its place below. If a session note or template changes again before the DM chooses,
  use the same warning to explain why the comparison now shows a newer version of the file.
  In the encounter editor, one line for each part that differs says it in the
  DM's words (`your draft says “…”; the file says “…”.`). Under `Compare source text`, show the file on the
  left and the original draft on the right (`file_first`).

## The Reader

### Reader parts

The Reader parts (`src/gui/kit/markdown/`, `src/gui/pages/reader/`) give every page its Markdown and its entry
views. Links, rolls and roll tables that the DM presses go through the app's state context, so a page needs
no handler for them.

**Markdown** (`kit::Markdown`) draws headings, paragraphs, emphasis, code, quotes, callouts, rules, lists, task
boxes, tables and figures. The note editor's parse is the one parse (`note_editor::parse`), so a reader and
the editor cannot disagree about a block. The Reader never changes the words to resolve a link.

- **Roll tables.** A table with a `<!-- splat:rolls … -->` marker, or whose first column reads as the ranges
  of a die, has **Roll** and a field for a physical roll below it. A first column headed **Level** needs
  the marker, even when the levels cover every face of a die. The rolled row is marked. The result has
  `Copy`, and `Add to Log` where the page takes it. It ends at the table's next roll or a change of that
  table, and stays through any other change of the note. A table with no marker also offers `Add to roll
  tables`, which writes the marker.
- **Headings of a note** (`markdown::page`). `#` to `####` are `Display`, `Title`, `Section` and `ProseStrong`,
  at the left edge of the words and with no rule. The space is 32 px above `#` and `##`, 28 px above the others,
  8 px below, and 16 px between two headings. In the editor, one empty line beside a heading is drawn as this
  space, so it does not change when the DM starts to write. More empty lines keep a row each. A new line that
  waits for words (`Ctrl+J`) stands as its first word will, so that word moves nothing. Only the line of a
  [page that opens](#notes-and-templates) takes no room before that. The parts of
  an entry (`##` and `###`) are `Section` with a rule.
- **Figures.** Local art stands in place, found as Obsidian finds it. It is as wide as the pane at most, 520 px
  high at most, and has `S` below it. A press, or Enter, opens it full size. When no image shows, the
  words say why, muted: it is not found, several files have its name, it lies outside the campaign folder, or
  Splat cannot read it. For an unreadable image, name the file and tell the DM to repair it and press F5.
  In a fixed frame, show “Cannot read image” and put the file name and retry steps in the hint.
  A picture file that changes on disk shows its new pixels with the next read of the campaign.
- **Callouts** (`> [!kind] Title`). A bar, the kind in muted words, then the title in strong prose
  (`Warning · Bridge out`). The words of a callout stand upright, and those of a plain quote are italic. Three
  families have an icon beside the title and stand on the raised ground (`markdown::page::Quote`):
  `read-aloud`, `secret`, and `warning`, `danger` or `trap`. The ground is the same for all three. The icon and
  the colour of the bar tell the kind. The ground has air above the first line and below the last. In the editor
  it reaches `XS` into the lines beside it, so no line moves. Other kinds have the bar only. `[!kind]-`
  starts closed and `[!kind]+` starts open, each with a fold arrow before the title. In source, the marker
  shows.
- **`==Words==`** have the soft mark colour (`highlight`) behind them, also in a table. The four signs stay, and are
  faint.
- **Code blocks** stand in a box of the `well` colour. In the editor, its first and last rows are the lines of
  the fence, which show when the caret enters the block.
- **Heading folds.** In the note editor and in a plain note, a heading with content has an arrow after its
  words. The arrow of a closed section always shows. The arrow of an open section shows under the pointer, with
  the keyboard, and while the DM writes the heading. A fold hides everything down to the next heading of the
  same or a higher level. A folded child stays closed when its parent opens.
- **Folds in general.** Each view keeps its own. A fold ends when its marker changes, the view shows other
  words, or the view closes. Folding never writes the file. Tab skips hidden words, and so does Copy in a view
  that only reads. Find opens the parts that hold a match, and closes them again with its bar. A jump opens
  the sections above its place.
- **Embeds.** A paragraph that holds only `![[Note]]` or `![[Note#Heading]]` shows a read-only preview, inset
  by `S` from a hairline, with a `From` link and `Read only`. When the note or heading is missing, the name is
  ambiguous or the note already stands around the preview, a warning says so and names the correction. Embeds
  expand up to three levels (`lookup::embed::DEPTH`), and deeper ones stay links.
- **Comments** (`%% … %%`) can span blocks, and one with no end runs to the end of the note. Readers, titles
  and previews leave them out. The note editor shows one muted mark. Edit them in source.
- **Hidden data.** Readers hide Splat's own data, and any heading or rule that would then stand over nothing.
  A cell past a table's head shows in a column of its own, so no words are hidden.

**Links.**

- A note link opens Lookup. In Library it opens in place, and in World its host decides. A web link opens the
  browser. A dice link asks for its roll, with Shift for advantage and Ctrl for disadvantage. A bold name links
  to Lookup only when it resolves to one entry. Other bold words keep the prose colour.
- `[[Name]]`, `[[Name#Heading]]` and `[[Name|text]]` resolve against World notes and the entries that the
  campaign can use. `[[Note#^id]]` opens the note at a block. The block id ends a paragraph or a list item, and
  readers hide it. A relative Markdown link starts from the folder of its file, and `./` and `../` name only
  that place. In a table row, write `\|` for the bar in a link, as in Obsidian.
- A link to a heading of its own note stays in that file, also when a sync copy has the same id. When one
  creature id is all the words of a link, the reader shows the creature's name.
- While the campaign loads, a pressed link waits and opens its exact match when it is ready. A new search, or
  closing Lookup, cancels it. With no match, Lookup shows suggestions.
- When a name fits several notes, a chooser opens. In Library a repeat read of the same catalogue keeps the
  choice open for the same entry, link, heading and matching files. A change to the matches closes it.
  The choices stand below the scrolling passage. The first gets the keyboard. Escape returns to the
  link and keeps the passage in place. When the files share one ID, show each source and path.
  The link opens neither file. The DM can inspect a specific file in Library to repair the duplicate.
  A missing name keeps its words, muted, over a dotted line in
  the warning colour. The line takes no room, and the paragraph with the caret draws both kinds of link the
  same. In an editable note, a press or Ctrl+Enter on it offers **Choose existing** and **Create**, with the path
  of the new file. Splat refuses a path outside the campaign, a hidden file and an empty name.
- Each link is its own Tab stop, in reading order, with its own ring. Its accessible name is its words and
  where it goes (`the bell keeper (opens Oskar)`). A view's links are Tab stops only where the view knows its
  scroll column (`jump_in`): a focus that the DM cannot see is worse than none.
- Every link target is at least 24 × 24 px, stays on its own line, and overlaps no other. A shorter link
  reserves the room in the layout, and its punctuation stays close to its words. Every line of a paragraph with
  a link has the 24 px pitch, so the baselines stay even. Links wider than that change no layout. The
  line, or the dots of a roll, covers only the words. In a stat block's Skills row, the target of a bonus covers
  its skill's name, and so does its fill under the pointer.

**Pressing and selecting.** A control in a reader acts at the release, or on Enter or Space. A press that moves
more than 4 px is a drag, and opens or rolls nothing. A sync between the press and the release does not end
the press, unless the control itself changed. Drag across the text to select it. Ctrl+C copies the words in
reading order, with a tab between cells. The selection belongs to one entry in one reader, and keeps its
characters through a scroll or a resize. Another press, other words or a raised layer clears it.
Fields, editors and readers use the same `selection` fill behind the letters. Links and Markdown signs
keep their own text colours. A 1 px line marks each end of the selected text. A field keeps its 2 px
caret at the moving end. The lines stay at the ends across a wrap or a new paragraph. A menu keeps both lines.

**Work.** A document builds and paints only the rows near its view, places its own rows, and keeps its parse
until its words, its links or its width change. Give an unchanged text as the same `SharedString`, so a quiet
frame reads none of it. Consecutive `##` sections are one document (`sections`), so a long note costs only the
rows in view.

**Jumps.** A pane that shows a note holds one `markdown::PaneJump`, and gives its readers `lands(landing)`. A
jump goes to the first heading with its name, waits for images above it, and ends when it has landed, when the
heading is not there, or when the pane shows something else. The DM's own scroll always wins.

| Call | Use |
| --- | --- |
| `Markdown::new(id, source)` | Reader prose at `READER_MEASURE`, compact in a narrow column |
| `.document(NoteFile::of(&entry))` | The file shown: its links resolve from it |
| `.read_note()` | A DM's note at `NOTE_MEASURE`: single line breaks stay. In book prose they read as spaces |
| `.compact()`, `.full_width()`, `.wide_tables()`, `.one_width(px)`, `.ends_flush()` | Compact type at any width; fill the parent; give only tables the parent's width; give the headings, their lines and all tables one width; leave no space below the last words |
| `.fields()`, `.skills()` | A stat block's field rows; its Skills row |
| `.sections(at_top)` | Each `##` heading of an entry draws as a section heading |
| `.jump_in(&handle)`, `.lands(&landing)` | The scroll column the document is in; the pane's jump |
| `.find(&handle)`, `.excerpt(excerpt)` | Find's marks; a passage that a result opened |
| `.on_note(f)`, `.on_target(f)`, `.destinations(f)` | The page follows links, or says where they go |
| `.on_task_press(f)` | A task box gives the caller its byte and the state that the DM saw |
| `.selection(model)`, `.hole(range, element, nested)`, `.start(at)`, `.end(at)` | Mark the selected words in a note, put an element in place of rows, or draw part of the source |
| `.written()`, `.on_press_source(f)`, `.source_probe(&probe)` | Used by the note editor, which keeps the line breaks as typed and maps a point to a byte |

**Entry view** (`pages::reader::entry::EntryView`) is the one reader of a content entry, for Library, Lookup, the
run's panel, the DM screen and campaign entries:

```rust
// An entry of the index, kept by its revision.
EntryView::of_item(id, index, at, None).jump_in(&scroll).lands(&landing).find(&find)
// Other words, such as a draft. The text is made once for each revision.
EntryView::new(id, (revision, revision), move || EntryText::read(..), links)
    .run(RunValues { .. })        // the live values in a fight
    .related(element)             // the related entries
    .on_open(|link, window, cx| …) // a related, feature or spell link
```

World's note reader is one view for two hosts (`pages::world::reader::Host`): World's page and Lookup's
panel. A pinned World note takes the line of its facts from the same view (`world::reader::plain_values`).

### Entry reader rules

**The head.** Show the title, the kind line and a 64 px picture beside them. In Lookup the title stands in the
fixed header of the pane (`entry::name_line`), so the name stays in view while the entry scrolls. The kind line has the full SRD
name once. Lookup adds the campaign or package to it. Library adds only the folder that tells two packages
with one name apart (`Creature · CR 1 · ashen-marches/`), because its owner line names the package.

**The owner line** in Library has the state (`Chosen for this campaign`, `Cannot be read`), the path, `Edit in
Obsidian` where the folder is a vault, and `Show file`. A long path shortens, with the whole path on hover, and
the links wrap in a narrow pane.

**The tools** in Library fit one row: the ways to show the entry (`Read`, `Edit`, `Markdown`), the fight
action, `Pin…`, then the other actions. What does not fit goes into the menu at the right, and at the
narrowest widths these ways too. `Delete entry` is always last in that menu, in red. Back, Forward and another
entry close the menu. `Markdown` is read only for a book. The line of the file says `Built-in · Read only`, with
`Copy to edit…` beside it.

**The menu of a row** in Library lets the DM act on an entry without opening it. Use the same words and
reasons to wait as the tools of the open entry. Follow the usual row menu order. Include `Copy link` and
the ways to the file. For a package note in a vault, open the entry first to get
`Edit in Obsidian` in its row menu. `Edit` opens the entry in Splat. One function gives the acts of an
entry to both places (`library/acts.rs`). `Rename…` (F2) is for an entry of the campaign whose file has its name. It uses
the dialog, the link changes and the Undo of a World note, and the reader goes on with the entry. When the
file has another name, `Rename…` goes to the name of the entry in `Edit`. When another program gives the file
of the open entry another name, the list and the reader stay on that entry. `Delete entry` is for the campaign
and the packages of the DM. It is last and red when available, as in the reader. A draft of that file on
another page also stops deletion. Its result names who used the entry, and its Undo puts the file back while the
package is still in Splat. After it the next row opens, or the one before it at the end of the list, and the
list keeps the keyboard. The DM did not choose that entry, so it is not in `Recent` until the DM reads it.
When no row is left, the search has it.

**A draft waits for its entry.** Back, a press in the list, a copy, New entry and `Open in Library` open the
other entry in place of an unsaved one (`Library::leave_draft`). The row keeps the `Unsaved` mark, the drafts
menu lists the draft as `<name> in <place> · Library`, and the draft comes back in its editor when the
DM opens the entry again. Each entry keeps one draft. A link in the entry opens in Lookup, beside the draft. A
search shows no preview of an entry whose draft waits: `Press Enter to open “<name>”.` After a restart, the
draft that was open opens again, unless the DM asked for another entry meanwhile. The others wait.
Follow each move of the file, even after switching drafts or typing while the list refreshes after
Save, Discard or Reload. If a copy is gone, the next draft can follow a move once a fresh list finds
the original alone at its path. An existing draft remembers the copy even after Undo or a restart.
A scan for one draft can also find a copy of an entry that the DM has yet to open. When Library
has seen two files with the same ID in one campaign or package at the same time, keep each draft
with its own file. If one file disappears,
offer the missing-file choices for its draft. A copy in a different source still allows a move within
the original campaign or package. The draft cannot follow that copy. These rules also apply when
the DM discards a draft, Library sees a copy and the DM undoes the discard.

**An entry that Splat cannot read.** Say one cause and what to type, and give the file line: `splat_name is
empty. Type the name after it.` The lines between `---` at the top of a file are its properties. `Fix in
editor` opens the editor at the line of the error. When only property lines are missing, `Add the missing
lines` writes them. It keeps each line that is there and has an Undo. The kind comes from `splat_kind`, from a
property of one kind such as `splat_spell`, or from the folder, and the name from the first heading. There is
no button when the property and the folder disagree. An item with contents can be a container, so without
`splat_kind` the message asks the DM to type `item` or `container` first. A lost id becomes a new one, and the result says so. When
another file has the same id, Splat writes nothing and names that file. A wrong line stays for the DM. A
flagged value and a broken link have the same way to their line. A file that is not text, or that the system
refuses, has no text to repair: the message names the cause and offers `Try again`, and there is no Source and
no `Edit in Obsidian`. Splat never changes such a file. When it stops reading under a draft, the draft stays,
and no choice writes over the file.

**The body.**

- A page that draws a value block above the entry says when that block has no row (`empty_value_block`), so
  the prose starts where a plain note's does.
- In Library, a stat block has two columns when two `READER_MEASURE` columns and an `XL` gap fit
  (`kit::columns`). The numbers stand at the left and the words at the right. When the words are longer than
  the pane, the first sections go under the numbers: whole sections when both columns fit then, else single
  actions, else as many as the first column has room for. A long entry with no stat block can use two or three
  columns. A split falls at a section or a paragraph, never after a heading. Keep short passages, reference
  definitions and marked data together. A wide table takes the available width. Other readers keep one column.
- After the body, in its scroll area, come the closed sections `Source text`, `Automatic and manual rules`
  and `File and source`. The second says what Splat applies and what the DM must apply by hand. The third says
  only where the entry comes from. Omit an empty section. Related entries, Here and Mentioned in stay above.
- Empty readers say `No entry open` or `No note open` and the first step. When a search or a filter empties the
  list, that step is `Change the search or filters to see notes.`, not a choice from the list.

**A stat block** has a heavy rule, the identity, AC, HP and initiative, and a tight attribute table with
right-aligned numbers. No card surrounds it. `MOD` and `SAVE` stand once above each half of the table. An
entry's picture stays `S` clear of the scroll bar.

- A detail row's value keeps at least `VALUE_LEAST` beside its label. In a narrower column it goes under the
  label. Labels stand on the baseline of the value's first line, and every line has the 24 px pitch. A skill
  and its bonus wrap as one unit, and so does each sense.
- Vitals come once, from the stat block table of the note. The printed source text stays separate. A bad cell
  warns with its line, and the other values still show, also in the run panel. A rejected vital keeps its
  original text. An absent saving throw leaves an empty cell. Unknown rows stay readable.
- CR gives a missing XP and proficiency bonus. A value that disagrees with them gets a warning, except for
  lair values. Splat never reads a number in a link, a comment or code as one of them.
- A party member in Library, Lookup or a pin has the Party page's numbers in place of the identity and vitals of the note:
  HP with its source, AC, passive scores, DC and conditions, then the sheet in the order of a narrow Party page:
  the checks and what is left, then actions, spells and traits (`party::shown_member`). A trait shows all its
  words, so that Find marks them where they stand. More than one spell can be open. The line under the numbers
  says where the HP is from and when Splat read the sheet. After a long rest in Splat, both places say that
  what is left is from the sheet (`Party::rest_note`). A member made by hand has initiative and Passive
  Investigation in a line of their own. Print the DM's own words from the note after the numbers, and no text
  that Splat made from the sheet. When the DM changed that text, print each word and table of the file, and
  nothing of our own twice. One line above it says that its numbers are from the last save, and gives the
  present HP. A sheet that is not in the party keeps its note, with `Character · Sheet read 3 h ago`. The
  search leaves out only the HP sentence that Splat writes in a sheet's note (`generated::hp_sentence`). With
  one change in it, the sentence is the DM's.
- A new CR changes the rating, its XP and its bonus in the cell. All other words stay. When a number there can
  be the DM's own (`XP 25 more at night`), Splat keeps the note and says why. The CR field takes a rating only.
- New creatures keep identity, CR, speed and ability scores in the table. A creature template omits HP and AC
  until the DM sets them.

**Spells and items** show each fact once, with no empty rows, in the detail rows of a stat block. The identity
line comes first, in italics: `Level 2 Evocation`, `Medium Armor`. Spells follow the book's order: Casting
Time, Range, Components, Duration, then Classes in muted words. Concentration and Ritual stand in those
values, and only when true. An item's attunement is in its identity line. Armor says `14 + Dex (max 2)`, a
shield `+2`, and a weapon its damage, range, properties and mastery. How Splat keeps an item (`stackable`) is
no fact.

**Imported rules** reflow for reading, and the stored note does not change. Only a named paragraph such as
`Acid Breath (Recharge 5–6).` gets a bold title (`design::reader::run_in_title`). Rows of numbers become a
table.

## The catalogue

Library is one catalogue of built-in, package and campaign entries. Its [header](#page-headers) has the
count of the scope, the files to fix, `New entry…` as the main act, and `Manage packages…` in `⋯`. When Library
cannot read its entries, the message has `Try again`. With no campaign open, a package is the next step, so
`Manage packages…` stands beside `New entry…` as a quiet act. Only the campaign decides its place, never an
edit. The page then says what it is for and which actions need a campaign, and gives one quiet action:
`Create campaign…`, which opens the start page, or `Open a campaign`, which opens the rail's switcher.

**Scope and sections.** Library opens on `This campaign can use`. `Made for this campaign`, `Everything on
this computer` or one package changes the list, never the active campaign. The menu gives each choice its
count, also `(0)`, and the closed menu has the same words. Another scope starts at `All kinds`. Keep the
search and the open entry. An entry that opens from elsewhere, or that an Undo brings back, leaves a list of
`All kinds` as it is. A list of another kind goes to the kind of the entry. In the interface say package, never module. The scope menu stands in the page
header, beside the count of the scope. At 900 px and more the sections have a column. In a narrower page they
are a menu beside **Filter**, and the closed menu ends with the count of the list (`Creatures 344`). Hide the
entry list when it would crowd the source editor. Each section has its count, and a heading has none. During a
search the count is of the matches (`Found::in_kind`), and a section with none stays in its place, dimmed.
Hide a section that the scope has no entry of, and its heading. The total of
`All kinds` is only in its accessible name.

**All kinds comes in groups** while there is no search and no filter (`LibraryIndex::grouped`): `Recent`, the
last five entries that the DM opened, then `Made for this campaign`, then the kinds in the order of the
sections. An entry has one row, in the first group that holds it. World notes and encounters of the campaign
have a page of their own, so this list does not have them. Rows keep their places while the DM opens entries.
`Recent` changes when the DM asks for other rows. An entry that the list opened by itself counts when the DM
reads it. While such an entry is open, the groups show from the first, and the entry stays the active row.
Another campaign starts with no `Recent`. The keyboard passes the headings. A row leaves out the source or the
kind that its heading says.

`About <package>` is the first row of a package's sections, and the first item of their menu. It opens the
manifest, which is no entry and is never counted as one. Its mark is the error icon for a manifest that cannot
be read, and the warning icon for a deleted manifest or another problem. A choice of section closes an About
with no draft.

**Search and filters.** `Search name or text…` searches the chosen section, and another section keeps the
words. `type:` with a kind (`type:spells`) or a creature type leaves out the rest, as in Lookup. New words
close an About and open their best match, also when only close names match. Here and in Lookup, a space at an
end or a capital letter makes no new words. Down starts from the open entry. The reader follows the arrows
after a pause. A row that opens on Enter only (below) waits for Enter. Enter from the list goes into the
reader. From Search it opens the entry and keeps the keyboard in Search. A form stays open through a pause. An
unsaved edit keeps its reader through a pause, and the best match is then the active row
(`Library::leading_row`). A press opens the other entry. Space and Enter from Search keep the keyboard in
place. An entry that the DM opened stays while the DM changes the section or the filters
and the list holds it. A change outside Splat never moves the reader to a better match. The heading is
`Results` with a search, `Matches` with filters alone. When only close names match, say `Close matches only.`
(`matching::CLOSE_NAMES`). Creatures, spells, items and All kinds each keep their own filter. A search starts
with the filter of the list and keeps its own changes. The menu's counts are for all the entries of the
selected sources; `LibraryIndex::choices` works them out once for each change.

**World and Encounters in a search.** The Library does not list the World notes, the encounters and the groups
of the campaign, and gives them no section and no count (`Note::has_own_page`). A search in All kinds shows
their matches among its own, in one order. Such a row says `In World` or `In Encounters`, and a press or Enter
opens it there. Beside a draft whose file changed, or while two files have its ID, it opens in the Library. It
never opens as the preview of the best match (the reader says `Press Enter to open “<name>”.`), and its menu
has no `Edit`.

A search in one kind counts the matches of the other kinds beside the heading (`<N> more in other kinds`). With
no match here, say `No entries in <kind> match “<words>”.` with `<N> matches in other kinds` below it. When no kind of these
sources has one, count the other sources in the same way (`Found::hidden`). The count comes from the lists and
the index, and ranks no hidden entry that has the words together. One press shows them and keeps the words and
the filters. The sources change only when they hide the matches.

**The first entry keeps its place** when a side panel opens or closes, here and in World. Between the search
and the entries stands one line of one height: `Filter`, then the heading, or the section menu on a narrower
page. There `<N> more in other kinds` and `Searching…` stand under the list. The filter chips have the line
below. A note about the results is one line, cut at its end.

A scope with no entry gives one primary `New entry…`. Enter in Search opens the row, and Ctrl+F then opens
Find in that entry.

**Rows.** A row has what a DM chooses by. Creatures, spells and items show their facts in a second line: `CR 3
· AC 15 · Max HP 52 · Monstrosity · Large`. Leave `S` between these rows, or `XS` when the sections column
cannot fit even with the side panel closed. Opening the panel keeps that gap. A list wide enough for a column for each fact has
one line for each row, so a wider list never shows fewer facts. `Fact::of` has the facts of each kind in their
order. When a party member’s AC differs in the open fight, the second line, accessible name, hint and
reader distinguish `Fight AC` and `Saved AC`. Keep them as one fact before a search excerpt.
Both layouts label the sort `Saved AC` while the party is in a fight. Always sort on the saved
value. The list shows and sorts by `Max HP`, even when the reader shows current HP. Keep room for short prices and bonuses in item names and
for common pairs of creature sizes. Once every column fits, give Habitat or Class the width
beyond a 300 px name. A kind on its own follows the name by `XS`.
The last heading can use the space above the row menu and scroll bar. The fact that sorts the list stays
when others go (`facts::kept`). A missing value is `—`, and of a yes or no only the `Yes` shows. When no fact
has a value to show, keep the kind beside the name, such as `Equipment`.
The source follows unless the scope says it (in a table only when two entries have
one name), and then the folder that tells two files apart. When several sources each have namesakes
in different folders, the table keeps both the source and the folder. In a campaign or package show only the end that
differs: `East/`, or `…/East/Old/`. Two files in one folder show their file names.
When two packages share a name, keep the package folder before that ending.
Keep the words that differ in each folder, even when the paths start and end alike. If two folders
each hold files of the same names, show both the folder and the file.
Keep the source and folder clear of the row menu, also on hover. Reserve its space for rows with numbers
so the button cannot hide the last digit. Omit whole facts from the end first,
and in a table the name keeps at least half of the width beside a folder. When a filter fact matched, show it
(`Class: Wizard`). Fit the line around the matching value and include it in the hint.
When only the text matched, the second line is the kind and a short excerpt.
Fit the excerpt around the matching word in the space the source leaves, also beside Lookup.
Keep the source beside the excerpt when another entry has the same name. Always keep
`In World` or `In Encounters` after an excerpt that opens on that page. Keep a distinguishing
folder last and fit the match before it. A fault takes precedence over the excerpt. Keep the first warning
and fit whole warnings and facts after it. Omit the separator at the cut. Hover gives the
name, every fact in full, also those that the row has no room for, the path and the excerpt. A built-in entry
says `SRD` when a package or campaign entry has its name. An item whose source says nothing about attunement
needs none.

Press a fact heading to sort the rows. Press it again to reverse the order. The arrow shows the order.
Keep the headings on one line, even beside Lookup. In a compact row offer headings for the first five facts, including the active sort. When some facts or headings do not fit, `More sorts`
offers the remaining choices after the compact headings or beside `Name` in a table.
Keep the selected heading visible. Entries without the fact come last in both orders, and equal ones go by name. Each
kind keeps its order until Splat closes. A new order shows the start of the list, and its first row is the
active one. An entry that the DM opened stays open, and one that the list opened gives way to the new first
entry. A search has its own order, the best match first, and no headings.

**An entry that the list did not open.** A link, `Open in Library`, `Create entry`, a copy, `Show the original`
and `Open it` follow one rule. A new entry and a copy open with the keyboard in the editor.
Use the DM’s last choice of `Edit` or `Markdown` when the entry has a form. Otherwise use
`Markdown`. The others open to read.

| The page | The entry |
| --- | --- |
| No search and no filter | Opens, and the list goes to its section. A filter that this section kept and that hides the entry is cleared |
| A scope that hides it | The same. The list widens: `Splat changed the list to everything on this computer, to show <name>.` The result of a new entry or a copy says it in the same line (`to show it`), so its Undo stays in view |
| A search or a filter | Opens. The list stays, and says `Outside these results: <name>` when it does not hold it. When another entry shares the name, give the source before the name. Add the folder for two entries of one source |
| An unsaved draft | Opens, and the draft waits for its entry. A link in the draft opens in Lookup |
| A draft whose file changed | The draft stays in the editor. The entry opens in Lookup, a copy is only made, and Create waits |

A copy waits to open while the Library reads its files again. When the DM opens another entry, a form or
another campaign, asks for other rows or undoes the copy in that time, the copy stays closed.
Redo of a copy or a new entry restores the original files and IDs at free paths, with the campaign’s
choice. If a file or its choice cannot come back, leave the others alone and keep the text for retry.

Back and Forward put back the file, the scope, the section with its order, the filters, the search, the group
`Recent` and the place in the list. A link to a heading or block starts a new visit even within the same file.
Each visit keeps the reader’s scroll position and the editor’s caret.

**Files to fix.** The header's `<N> files need fixing` opens a menu with a link to each problem, five on a
page with `Page <N>`, no wider than `READER_MEASURE`. A file counts once, however many faults it has, and a
file is its owner and its path. The error icon means that a file cannot be read; else the icon is the warning.
While a changed file holds the page, give that reason first and show the files as text. A row marks its file's
faults: the error icon with the cause or `Line 4` for a file that cannot be read, and the warning icon with
`Same entry in two files`, `First heading differs`, `2 broken links` or `Needs fixing` for any other. The kind
`Cannot be read` holds the unreadable files.

A file that cannot be read has the file name as its title, and its message says `this file`, because the
file line has the path. Offer `Try again` when the disk refused the file, and `Fix in editor` when its words
are at fault. The editor opens with the caret on the line to fix. If `splat_kind` opens a list or a group,
show a valid single kind at the first error. For a campaign or package file, show its kind.
When only the namespace identifies it as one of the two, give both examples.
For an unclosed bracket on a single value, show the expected value or type. The schema takes the number 2.
If the campaign file under repair has lost its ID, show the registered ID with a reminder to check the file
and a Copy campaign ID action. Leave the replacement to the DM.
If only the letter case of `splat_kind` is wrong, show the exact spelling. In the editor, name up to three broken
links, each with `Go to line <N>`. The state of a repair draft comes from the draft, checked as Save checks
it: `Unsaved` means that Save would take it. A draft that Save would refuse (another UUID, kind or key)
gives Save's reason and blocks Save. A read-only file says `This file is read only. Make it writable, then
try again.`

A manifest that cannot be read offers `Replace with a basic <file>`, with help that names the fields which
the replacement removes. A deleted one offers `Write the manifest again`. Both leave an Undo. Write to
`Package.md` only when the path is free. A README stays a README: prose with no Splat field is not a broken
manifest, even in `Package.md`. Name the occupied path and ask the DM to move that file first.
Keep the file read-only in this repair view, including when it is empty.

Keep the source and relative path in each deletion result and its Undo, even after the last namesake
leaves the list. Give the same details for drafts with the same name.

A missing entry is named with up to three notes that need it, then a count (`Lost Patrol needs Scout, which
was deleted.`). Its repair opens the note's source at the line of the link, and that line keeps the longer
words while the entry is open. A package that is not there is named as a package, without a claim that a
file was deleted.

**The reader.** `Read`, `Edit` and `Markdown` change the mode. An entry with no form and a built-in entry have
no `Edit`. The tools that do not fit go to More. The state line names the owner and what the campaign does
with the entry (`Chosen for this campaign`, `Required by this campaign`, `Not chosen`), then the path, `Edit
in Obsidian` and `Show file`. A file that is gone shows its path with no link. `Choose for this campaign`
saves the choice of one entry. `Use whole package now` on About takes the whole package, also when each entry
of today is chosen, because it includes the entries of tomorrow. Its help says so. Name the package in each
result and Undo, with the folder for namesakes and the relative path for one entry. Each choice has its
own Undo and Redo. Check just that package’s row and keep other lines. Before restoring individual
choices, check that each still names the same file. This includes Undo of `Use whole package now`.
A failed Undo keeps its result.

A creature that the campaign uses offers `Start fight`, or `Add to fight` while a fight is open, and `Add to
<name>` for the open encounter or group. A draft of the creature blocks them. `Make NPC note` makes one
World note with a link to the campaign's creature, and opens it in World. If the name is taken,
select it in `NPC name` for replacement. Show the destination as the DM types. `Create NPC note`
or Enter uses the new name and links to the same creature. Check the name again when Lookup refreshes.
If the file moved away, the DM can use the same name. Check the path again before writing.
Cancel leaves both files alone.
For either name, check the creature’s file against the version the DM chose before leaving another
draft. If the file changed, disappeared or now belongs to a nested campaign, name the file and
create nothing. Keep the name the DM typed. Show the reason in place of the destination until
the DM edits the name. A changed campaign ID at the root alone still permits
explicit creation at a free path under the usual template rules.

**Add to encounter…** is on each creature that the campaign uses, also a built-in one: in the reader and the
row menu of the Library and Lookup, and in World for an NPC with a stat block. With the editor open,
**Add to <name>** adds to the selected group or the starting roster in one press. Use **Add to encounter…**
in the reader or row menu to choose the starting roster or another encounter. The dialog asks how many and
shows up to six encounters. It shows the open encounter first, then planned encounters, drafts and the
others in Ready. A draft of a planned encounter keeps its place. New drafts are
in the order of their names, and the others keep the order of the list, here and in Encounters. The first
one has the keyboard. The search finds the rest. Show a draft’s roster and difficulty in both lists.
Keep the same label on the choice, the button that adds the creature and the result.
**New encounter** opens the editor with the party and the
creature, and the keyboard is in the name. The creature goes in the draft of the encounter as a click in the
search of the editor adds it: it counts up the last row when that row is this creature with no changes, else it
is a new row. Splat writes no file: the DM saves in the editor. The result has **Undo**, which takes back only
that count or row and refuses if the row changed. The result can take the DM back to the editor with
**Open encounter** or **Open draft**. Before a fight, the count applies to all these actions. Show it
beside the first action that uses it, **Start fight** or **Add to <name>**. Keep it visible even when
that action moves into More. An invalid count stops the action in the reader and in its row menu before
the DM chooses an encounter. The count belongs to one creature in one reader. A second reader keeps its
own number and unfinished input. After Arrange, Lookup keeps its count and the addition stays in **Recent actions**. A different entry,
closing that reader or starting a fight ends the count. For several copies, name the count in the menu,
the accessible action and the drag preview. An NPC joins only once.

**A draft and its file.** An action that uses the saved words of an entry waits for the draft of that entry
alone: `Save or discard the changes to this entry first.` An Undo that takes away or changes a file, and `Copy
<name> to <package>`, name the entry of the draft instead. The other entries have all their actions. While the
file of the open draft changed, the page stays there, and its other actions wait and say why. A file that
changed while its draft waited asks when the DM opens the entry. For a move, the file line shows the new
owner and path with `Moved on disk`. Leave out the old campaign choice. The comparison names both paths,
including enough of each folder to tell them apart. Offer `Save my draft to <path>` and repeat the destination
in the confirmation menu. When the file is gone, say `This entry’s file was deleted on disk.
Your draft is safe until you choose.` and offer `Save my draft again` and red `Close entry and lose draft`.
The result of the second names the entries that need the deleted note and offers `Undo close <name>`.

**The form of an entry.** `Edit` shows a creature, a spell or an item as a form: the name, the values of its
tables, and below them the other text of the note in one editor. A change writes one cell of the table and
keeps each other word, so the form and the Markdown are two views of one draft with one Save. The form has the
rows that Splat knows, also the empty ones; a value in an empty row adds the row to the note. A new ability
score takes its modifier and its saving throw along, when the old score gives them (with or without the
proficiency bonus). Else they stay. Below the scores, name each fixed modifier or save and its value for as
long as the draft contains it. Splat changes only what it read and understood: a
name with marks that only YAML reads is not for the form, and its field says to use the Markdown. Words that a
table cannot hold (an open `[[`) stay in their field and in the kept draft. Save waits and names the field,
and outside the form the words stand in a message with `Discard these words`. Give each button the
accessible name `Discard words in <field>`. Name the field and entry in its result and Undo.
Each discard has its own step. Undo and Redo of a field discard or a correction follow the draft
when another entry opens. Leave that other entry in place. If the file changes, **Your draft** and **Copy my draft**
include the Markdown followed by each unfinished field with its name. These extra lines stay out of
the file. When the draft cannot be saved, offer `Resume editing` and explain how to correct it.
Resume leaves the file unchanged. Save checks the original version again and asks before replacing
changed text. A size, a type, a school or a
rarity has suggestions and accepts other words. A spell has `Ritual` and `Concentration` with `Yes` and `No`,
because these rows win over the words of its casting time and its duration. Give Duration a full line
so its time fits after the concentration rule. If Duration says `Concentration` alone or starts with
`Concentration,` or `Concentration up to …` and the flag says `No`, readers, spell cards and filters follow
the flag. The form and Markdown keep the words and ask the DM to correct one field before saving. Other
sentences such as `Concentration ends when the bell rings` stay as written. A value that Splat cannot use says
why under its field. The form leaves out the printed stat block and the data that only Splat reads. The editor
that the DM chose last opens the next entry with a form. A repair at a line that the form does not have opens
the Markdown for that entry only. The words stand beside the values from a pane of 984 px, and below them in a
narrower one.

**New entry.** The form has Entry name, Kind, Destination and Folder, then `Will create <path>` or why it
cannot. It opens with the keyboard in Entry name. The kinds that a DM makes most come first, and `Effect` and
`Rule group` come below a line. `Feat`, `Species`, `Background` and `Class feature` make a rule with that
category, which the Library lists in Character options. The kind starts as the section's (`Item` in Items),
and as Creature in a section with no kind of its own. The folder starts as the kind's own, and another kind
changes only that default. Suggest the folders before the DM types. `Choose for this campaign` starts on for a
package, and its help says what it saves. When the campaign takes the whole package, say so in its place.
Create waits while the name is wrong or its file is there: `<path> is already there.` That covers a file that
the Library does not list. For an entry, `Open it` opens it and keeps the form as a draft. The keyboard goes
to the entry's row, or to the search when the list does not hold it. The form alone says why it waits: Enter
adds no line to the page. When a changed file blocks the form, give that reason and offer `Return to editor`.
Discard names the new entry and leaves an Undo. The preview, result and Undo use the same destination,
including the folder that tells packages with one name apart. Show `Created “<name>” in <place>.` with
`Undo create <name> in <place>` in the entry's reader. A new creature starts in its empty Armor Class.
While a creature of the DM lacks its Armor
Class, its Hit Points or its actions, its reader says so (`Not set yet: Armor Class, Hit Points, actions.`),
and `Add Armor Class` opens the form at the first of them (`Add in Markdown` for a DM who chose the Markdown).
Check the Actions section itself. A later Notes section leaves the reminder in place.
Every reader shows `—` for an Armor Class or Hit Points that are not set.

**Manage packages.** `Add folder` adds a package folder to Splat. A folder with the id of a package that Splat
has is a copy: say so, ask for a new name, and offer `Add as a new package`. Its result offers `Use the copy
in encounters`, which points the campaign's encounters and groups at the copy. `Create package` shows the path
that the name gives. Each of `Your packages` has `Show entries`, and `Remove from Splat`, which leaves the files, names the
campaigns that chose the package and the encounters that lose creatures, and has an Undo. Enter in a field
runs the action of its section. Name packages that share a name with their folder. `Close` stands at the foot
of the form.

**A rename.** After a new name is saved, offer `Change links from “<old>” to “<new>”.` with `Update links`,
in that entry's reader only. The update reads the entry's file again first: when it does not hold the saved
text, it writes nothing and says why. It changes only files that hold what Splat read, and names the ones
that it kept. `Undo link update to <new>` puts back those files and brings the offer back.

### Lookup and copies

Lookup searches the built-in rules, every registered package, the campaign's entries, session notes and the
Timeline. To read a creature in Lookup does not choose it for the campaign.

**Search filters.** World, Lookup, its tile and the canvas's **Add note** share one query
(`lookup::filters`). `in:`, `type:` and `mentions:` at the start of a word offer their choices, and the filter
button offers the same three as `In place`, `Type` and `Mentions`. `type:` takes a note type, a creature type or
a kind (`filters::Kind`: `type:spells`, `type:sessions`). `in:` and `mentions:` find World notes only. A result
must match every filter and have every free word. Quote a value with spaces; the menu writes
the first quote. While a value is unfinished, ask for it (`Choose a place.`) before an empty result. A chip
takes out only its own filter. In the tile and the canvas's picker, the count is on the button and the menu
takes filters out, so the first result has room. World puts the typed filters at the end of `Filter notes`,
with `In place` and `Mentions`. Its checkboxes choose the types.

**Results.** List five results, or all six when exactly six match. `Show all <N>`, Down or Page Down past
the end lists every match in place, eight rows tall. New words return to five. Beside `Show all <N>` each kind
has its count (`Creatures 12`, `Spells 3`). A press puts its `type:` in the search, and the chip takes it out.
They have one line, and the kinds that do not fit are in its menu `More` (`Kinds` when none fits). The rows are 40 px: the name
and muted details, then an excerpt with the found words in the text colour and `Strong` weight (`kit::marked`), with no ground. A row that matched by its name
has its summary there: a note's own, the facts of a creature or an item, the first line of a rule or a session
note, or the first words under a heading. A party member’s summary uses current AC and HP, even
while the fight changes under the same query. A matching passage still comes first.
The row's accessible name says both lines. The excerpt has no
mark of a list, a tick, emphasis or a link (`world::lines::plain_lines`), and keeps the number of a numbered line. Search what the reader and the row show, never hidden data or comments. Exact titles and aliases come first, across entries,
sessions and events, then headings, facts and text (see **Searches**). A heading has a row of its own with the file's path. Two World
notes with the exact name show their types and paths, and none opens until the DM picks one.
When creatures share a name, show the source or the shortest distinct folder or file name before the facts.
Include it in the spoken row, in `Recent` and in the reader title.

The first match opens as the DM types, and Up and Down open a result as they reach it: that is one step in
the history. A press or Enter closes the list and gives the keyboard to the reader. Enter also waits for a
search that is not ready. A closed list has `Show <N> results`; a list of one has a down arrow beside
Search, so that its row can still be dragged. An open note that an edit took out of the results stays, with
`Outside these results`. The row menu has what the reader offers for the same entry: `Open in <page>`, `Pin to DM screen…`,
`Add to fight` during a fight, `Copy link`, `Add to <name>` for the selected group or the starting roster,
and `Add to encounter…` to choose a starting roster or a new encounter. Both Add commands stay in the
menu beside the editor. Ctrl+Z can take back an addition in one press while Lookup shows its result,
including in **Recent actions**. If the editor is on another page and the result is hidden, the first
press names the change. Press again to take it back. This applies when the message closes or when
Trackers or a generated NPC covers the reader. `Add to fight`
waits while several files have the id of the creature, and its reason names them. The menu leaves the mark on
the open row, and Ctrl+C copies the marked row. A
drop and the copy both check the file and the heading again.

The words stay until the DM changes them. A link leaves them with `Show <N> results`, and Enter in the search
then opens the best match. `Clear` empties the search and leaves the open entry. A closed Lookup opens again
with the entry that the DM chose and no list (`Seen::chosen`). The next Ctrl+K shows the list.

With no words, list under `Recent` the last five distinct entries and notes the DM read. Back and Forward
count as visits. A new link after Back keeps those visits in `Recent`. Skip previews while typing.
When two World notes share a name, the row and its spoken name give the part of each folder that tells them apart.
Using the reader counts as a visit even while the results stay open. While an entry is
open, fold them into `Recent (<N>)`. From the search, Up, Down and Enter move in the open list, as in the
results. Down opens a folded list, this one or `Show <N> results`. Another campaign starts Lookup again with its own `Recent`. The UI state keeps ten for each campaign,
so `Recent` is there after a restart.

**The keyboard** stays in Lookup while it is open. When the control with the keyboard goes away, what replaces it
takes the keyboard (`pages::lookup::keeps_lost_focus`): the results after `Show all <N>`, the reader after a
link, the name after `Generate NPC`, else the search. So no key runs a command of the page behind. Escape in
Lookup closes Lookup first, also beside an open Library form. Escape with a generated NPC on screen puts its
card away, and the next Escape closes Lookup.

**The reader.** A creature keeps `Pin…` beside `Add to encounter…` even when both wrap below the fight
and count. If those two buttons cannot fit together beside the picture, `Pin to DM screen…` moves to the
menu beside the name. Back and Forward put back the words that stood beside the entry, its row when those words
found it, and the place in the text. Their hints name the keys only while Lookup has the keyboard. A link that
matches several notes asks, and Back, Cancel or Escape return to its source. The panel stays open at every
change of page and section. The title line has `Open in World`, `Open in Library`, `Open in Party`, `Open this
session` or `Open on the timeline`; the button takes its own line at the text edge when the title line has no
room. The jump keeps the heading or the found passage and gives the keyboard to the reader of the entry. It
closes the panel, and the way back opens it again (`places::Places::left_lookup`). A found passage on the
first screen opens the note at its top. A passage further down comes to the top of the text, under the name.
Its mark stays until the text changes or another passage opens. On a window wider than the page and the widest
panel, a line ends the panel. While a Library draft whose file changed blocks it, say why above the entry. A
session note or an event lists up to three lines under `Found here`, and a press goes to that line.
Opening another row from its menu goes to the match in that row. Timeline opens the selected line of the
notes or the selected check, even when the words repeat. If the event changed, look for that line again.
Find keeps its place only for the same text. World
notes that cannot be read are one line with `Show`.

**New notes.** With a campaign open and no note of the exact name, offer `New NPC`, `New location` and a
menu of every type, with `Plain note`, under the name. When other notes match, the line under the list has
`New note`, and a press shows these under it. The list keeps its room and that line its height, so the
entry under them stays in its place while more words leave fewer rows. A choice gives the room to the entry. Offer `Place for new note`; new words clear it. A search with a filter offers no new note. The
result is World's own ([Messages and results](#messages-and-results)).

`Generate NPC` stands with an empty search while no NPC is held: a quiet button under the help, or after
`Recent` beside an open entry. The card keeps the NPC until the DM saves
or discards it, also through a restart ([Keeping a draft](#keeping-a-draft)). While something else is open,
one row names it with `Show`. Name and places scroll above Save, reroll and Discard.

**Trackers** is a view of Lookup, never a third panel. Ctrl+T shows it, and Ctrl+T again shows what Lookup
held, or closes the panel when Ctrl+T opened it. Its search field stands where the search of Lookup stands.
`Lookup` and Ctrl+K select the search words, even inside Lookup. In a note Ctrl+K can
[edit a link](#links-in-a-note) or resume a command. Ctrl+P and Ctrl+O go to Lookup in either case.
Escape closes the innermost menu or field first, then the panel. Close closes the panel. A tile stays open.
Ctrl+T restores the last tracker control and scroll position. When a notice is due, clear the search
and start at the top. Focus the search when the last control is gone or outside that view, and the setup action when no
tracker is in play.

`Find a tracker…` filters trackers, lines, actions, day marks and notices. A match of the tracker or of an
action shows all its lines, else only the lines that match. The order is `Now due`, `Pinned`, `More trackers`,
`Coming up`, `Finished`, `Day marks`, then the problems, each with `Open note`. Use `Pinned` and the fold of
`More trackers` only when both groups have a tracker and the filter is empty. A tracker that cannot be read
is one of the problems, with its reason; the others go on. For a note in play that is not found, offer `Campaign → Rules and runs` in place
of `Open note`.

With no campaign, say `No campaign open` and offer the way to one. Offer `New tracker` at the foot of
Trackers or in its empty state. Ask for a name, start, optional goal, up to two buttons and an optional
reminder. Use a campaign house rule note in play, or make one and put it in play. Each tracker has one
menu with `Edit tracker…`, `Open note` and `Delete tracker`. Keep advanced rules in the note. Show unfinished
drafts above the trackers. Identify the saved tracker in the edit dialog. When its name field is
blank, use the saved name for the draft, the list of unsaved work and Undo. Reserve `New tracker`
for a new, unnamed draft. A draft blocks Delete and Undo for its own note and tracker key.
Name the discarded draft in its result and Undo.
Create, edit and delete have an Undo and a Redo. Redo of a new tracker brings back its exact words, with the note
that Splat made for it, and after that its counts.
If the tracker data block has a YAML comment, leave the whole block alone on create, edit, delete
and Undo. Name the file, block `Save tracker` and make `Open note` the main action as soon as
the form opens. Offer the same link when Delete or Undo cannot change the block.
With notes but none in play, also offer `Campaign → Rules and runs`.
Name unsaved switches in Trackers and point to `Save run settings`. Keep the saved rules in play until Save.
When the campaign file, its list of house rules in play or `Trackers.md` cannot be read, name the file
and show no tracker. Offer `Try again` and `Show file` for `Trackers.md`. If the warning hides an
edited value, show the tracker, the number as entered and whether closing Trackers will try to save it.
Say when the field is empty. If the ledger refused the write, tell the DM to fix `Trackers.md`
and choose `Try again`. This reads the file. Enter in the restored field retries the write.
When the field returns, say that the file is readable again and how to retry. Label the old error.
If a house rule or the campaign file takes away the field, keep the number and the reason
in the result. Say that the DM can enter the value or amount again when the tracker or action
returns. When the same button in the panel has a new effect, close the old amount field.
Explain how to enter a fresh amount or say that the button no longer asks for one.
If the list of house rules is invalid, name the list and its campaign file.
When the ledger contains invalid UTF-8, ask the DM to save it as UTF-8. Leave the whole file unchanged.
If a tracker repeats a mark value, name the note, tracker and value. Use the first mark only.
If a value or day mark repeats a table key, stop that tracker or day mark and ask the DM to keep one entry.
Explain how to combine the names only when an entry for that table has names.

**Due notices.** A notice is due when its value reaches its mark. Keep the count with the notices.
Name the first notice whose first line is out of view, including one hidden by a search.
Use the title row or the search row so the list keeps its height; in a narrow tile it has its own line.
`Show` clears the search and goes to the start of the named notice.
When the value falls back and no roll, `Done` or `Dismiss` names the notice, it ends
(`<name> is no longer due.`), and Undo brings it back. Start
with the tracker, line and mark it reached, then the notice’s words. Each table has its own `Roll <heading>` button and a field for a roll at the table,
with its results below. Show the die and the table name even while the DM types. Keep the field
in place when the button changes to `Use roll`. If the title is too long for the button, show it
above both controls. The screen reader names the notice, table, die and next name for each control.
Bring the new result into view for a roll or a typed die.
Two tables with one heading add their place and dice (`Roll Encounters (2, 1d8)`). A
table with names rolls for the next one and says how many are done; after the last, the button
and the field go, and the keyboard goes to what comes next in the notice. An Undo or Redo of a notice out of view shows the
notice. Proposed changes start ticked, and `Done` applies the ticked ones.
When a rule changes, each proposal keeps its tick and keyboard focus even if it moves.
For identical copies, keep the choices in order while the number of copies stays the same.
If that number changes and the DM had unticked any copy, leave all copies of that change
unticked and say `Choose the changes again.` Keep the other choices. Show the question in
Trackers and on the Due tile, even after a restart, until the DM chooses for that change
or ends the notice. While all copies are absent, omit their question and their draft.
If they return in the same session, restore their choices or pending question. If a
different number returns after a refusal, ask again.
`Dismiss` is in the menu of a notice with proposed changes, and says that it applies none.

Days of one mark share a row: `Done: Day 32` ends the oldest, and the menu has `Dismiss 2 days of Market`.
While the Timeline cannot be read, no day mark shows, and an error says so. When a notice may be missing,
including when a tracker with marks or a day mark is invalid, the rail, the Due tile and Trackers say so.
A jump from the rail, `Show notice` or a Due row uses the active
Lookup tile, else the panel, which takes the place of Notes. It gives the keyboard to the first control of
the notice that can act.

**Values and actions.** The value button has `NumeralLarge`, `/ goal` and the edit icon. Enter, Space or a
press opens its field with the number selected, at the same width and height. A tracker with `per` has a line
for each name, `XS` under its heading. Fit its actions between the name and the value, wrapping when necessary.
Keep the heading and its lines within `LIST_MEASURE` in Lookup, so the actions stay near each team.
Reserve a sign and three digits, or more for a longer goal or value, so the actions stay in place.
Omit the Enter hint in this shorter field.
A tracker with one value has its name, actions and value on one line in the same way, with History and its menu at the end.
With no actions, keep the value beside the name. Align a group's values after the longest
visible name. Leave spare width after the value, before History and the menu.
Put the value with the name and give the actions the full width below when that saves height
or keeps a button label whole. Count all the rows and include any extra lines of the name.
When two trackers have the same action label, include the tracker in the spoken button name,
the refusal and the Undo name and hint. Compare labels before adding the line or the amount prompt.
Keep the line in each name. When a rule edit creates or removes a repeated label, update the
names of earlier Undo buttons for those actions. Each button still undoes its original press.
An action that asks for an amount ends with
`…` and keeps the width of its name and field, so no other action moves when it opens. The hint lists all effects.
Keep keyboard hints for actions, History and the menu beside the pane when they fit.
Show a fixed change beside the label when the label has no number and the action changes only this line. Enter applies the number and Escape cancels.
Leaving a changed value, including closing Trackers, applies it once. On a click, apply it when the
button comes up, before the action runs. Switching programs keeps the field open. An unchanged number
closes the field without a write, even if the spelling changed. An action with a typed amount waits for
Enter. Keep a wrong number or a refused write with its reason until the DM edits or cancels.
Show the rejected number and the current value with the reason. Update the current value after a press
or an Undo, even while the rejected number stays in the field. If the field goes away first,
name the value, tracker and reason in the results. Compare a correction with the count shown
when the DM types it. After a rule change, offer Enter in a field
that stays open. If the field closes and the tracker remains, ask for the value again.
A tile can keep an old amount when its action changes. On each rule refresh, update the visible
refusal. Offer Enter for the original effect and Escape for a different effect. Retire the
instruction when the DM edits or closes the amount. If another rule note takes over a tracker,
close the field and point to the control now in Trackers. Wait only for a control that is missing.
Never retry on close.

When a press on a value or an action in Trackers, or its Undo, changes the notices above the list, the list
keeps its place under a still pointer. Where the scroll cannot do this, leave blank room above the notices or
below the list. The room ends as the DM scrolls, searches or presses Ctrl+T.
When there is room above them, keep the result clear of the focused tile’s tab strip and the tracker
line that holds the focused action. Check again when the window or tile changes width. When the
pointer moves or the DM scrolls, the result keeps its place so the DM can reach it. The actions
may then wrap or scroll under it.

Ctrl+Z takes back one tracker press. Ctrl+Shift+Z restores the same entries, rolls and result.
For a button on a named line, include that line in the Undo name and hint.
An event made with `Add to Timeline` has its own Undo. Taking back the press leaves that event in place.
An act's result says what changed (`Bell for Party changed to 1. First bell is due.`) and has its Undo.
Use one sentence for a reminder without words of its own, such as `Hunger reached 2.`
Keep the original values in the result. Say which notices are due and offer `Show notice` only while
the Due list has them. If a rule repair brings one back, restore its link.
Offer `Add to Timeline`, then `Show event` and `Undo add` while the event is there. The event keeps
the original result. An act records nothing when the rule note, `Trackers.md` or the campaign day changed since
the DM saw it, and says so (`Nothing was recorded for <action>.`). After a rule change, suggest a retry
only if the action is still available. A refused Undo keeps its button. When the button is hidden,
name its place after a rule change. A press or a deletion from its result belongs to Trackers.
A deletion from a history belongs to the original note in Lookup or World. A refused Redo
ends that step, so point to the original action. To retry a deletion, use the entry’s
menu in the history. A failed save records nothing and nothing
waits: the DM presses again. When a later change needs the act, Undo is refused, and the result offers
`Review delete…`. If the entry itself changed on disk, explain why Undo stopped and name its history.

**A tracker's history.** The clock icon, `History of <tracker>`, opens the house rule note in Lookup at that
history. Back or Escape returns to the button in the panel or Lookup tile, even with Notes open.
If the tile has nothing left to close, Escape closes Notes. Under the note's words,
each tracker and day mark in play has a fold, `<name> history <N>`, with its start value and one row
for each entry: its session where that changes,
its words, the value it left, and a menu with `Delete tracker change`. Repeat the full session label
in every row's menu, including the path when two sessions share a number and title.
The note's problems stand first.
Build only the rows in view. A deletion takes the rest of its press and the entries of a notice that it
raised. When it takes more than one entry, even from the same press, ask first. Name each change,
its session and the value it left, including the selected entry. Use the values in the history when the
review opens. Offer `Cancel` first, then `Delete together`. The result names what went with it and has an Undo.

**Copies.** `Copy to…` opens a dialog with Destination, Copy name (selected) and Folder, and says what it will
write. The folder starts as the kind's own, as for a new entry, and holds each entry that the copy takes
along. It checks what the entry needs. A copy to a package takes the campaign's own entries along that it
links to (`Also copies <entry>, because <source> links to it.`) and points the links at the copies. `Review
files and fields` shows each file. Name the entries that directly need each copy. Where names repeat, include
the original package or campaign and path. For a package, check the name of each file that will be copied.
Put a matching name beside the affected file. List the other required entries separately. The button says
`Copy`, or `Copy <N> entries`. For a campaign, check names, files and aliases at the destination. A copy
takes the place of its own original in name links. Say when other matches still require a choice, both here
and in `Make it yours`. A link by ID keeps its target. If the folder already has that file, say so. The next
word is the second try. `Try again` is for a check or a write that failed. A destination that changed since the review is
refused.

`Cancel` and `Copy` stand at the right end and stay in place while the DM types, while the review waits and
when Splat refuses a name: the dialog keeps the room of the warning and of the last review, and the button
keeps its words. A review with other lines can change both. Once a field differs, `Clear changes` is at the
left end, and `Undo clear` takes its place. Escape or `Cancel` keeps changed fields on this computer and says
so (`Your copy of “<name>” is not made yet.`). The drafts menu lists each kept copy by its source and
destination. To open one again checks it again, with the words that the original has now, and never submits
it.

A copy closes the dialog and opens in the editor. The result names the copies and their folder. It has
Undo and `Show the original` while the Library has it. For a copy in another campaign the original stays
open, and the result names the campaign to open. Undo opens the original again. It waits while a roster
uses the creature.

If the campaign could not choose a new entry or a copy, the saved file keeps its result and Undo.
Put a warning beside the entry. `Try choosing again` retries only the campaign choice. It never writes
another copy. The choice has its own Undo. Undo of the file waits for the Library to check the
choice. From another page, tell the DM to open the Library and try again.

A package entry with a link that only this campaign can follow names the campaign file and the
proposed package file. `Copy <campaign path> to <package>` copies that entry and points the link at
the copy. If the file name is taken, offer a numbered file without changing the entry’s name.
If the file appears after the warning, stop and show the next free file before the next press.
If several files have the required ID, name the package file, the requirement and each matching
file. Check again when the DM presses Copy. Leave the files unchanged until the ID is unique.
The result and Undo name both paths. Undo removes that copy and puts its link back.

## Files and recovery

A write replaces a file only while the file holds the bytes that Splat read. `file_batch` refuses any other
write and names the file (`<file> changed on disk. No outside edit was replaced.`). When the file of a draft
is gone, keep the draft and ask the DM what to do. A change of several files, or an Undo, has no new words
to save: refuse it and name the file. A change of several files writes all of them or none.

Move a deleted encounter, group, template, Library entry, World note, saved fight, canvas or character
made by hand to the Trash. On a disk without Trash, show the path and put the keyboard on **Keep the
file**. **Delete for good** applies only to that file and version. Both ways have Undo while the campaign
stays open. Undo also clears the copy in the Trash. If a move to the Trash fails, keep the file and say
why. An encounter, a group, a saved fight and a canvas also have Redo, which moves the file to the Trash
again. On a disk without Trash, Redo keeps the file and tells the DM to choose the command again. Use
`file_batch::NoteDeletion` for each of these files.

A single session note also goes to the Trash with Undo. Ask first when the disk has no Trash or when
several files share the session's ID. Name the files that go and what stays.

Splat reads schema 2 and Timeline version 3 only. A file with another version is a file that cannot be read.
Reading writes nothing. `splat check <folder>` lists every file that Splat cannot read, or reads in part,
and opens no window. A wrong field stays on disk, with a warning that names its line, and the rest of the
note works.

When the window gets the focus, look at the files of the campaign and of the registered packages again. A
draft whose file changed keeps both versions, and the DM chooses.

**Files with the same ID.** Keep all files readable. An action that needs a unique ID waits.
Rows show the warning icon and the count, such as `Same note in two files` or `Same entry in 3 files`.
Only a file that cannot be read is an error.

For notes and entries, show **Separate** beside the full path. Put the longest path first.
Use the shortest distinct end of the path in the accessible name, such as
`Make South/Gate.md a separate note`. For sessions, offer to separate the other files before the
file that Splat opened.

Say which file keeps the ID or key. When a specific encounter uses the ID, name it
(`Ash Watch keeps Rook.md.`). If the ID will no longer name a creature, tell the DM to use
`Replace` in each affected encounter. If only the NPC link loses its World note, say so.
Its stat block stays. With more than two copies, give the number that will still share
the ID after each change. Keep the next choices in view. Library shows the repair under the
reader in a section the DM can fold while comparing files. For a copied folder it also offers
`Make all <N> files in <folder>/ separate entries`. Links between the files in that set follow them.

A repair writes only a file that still holds what Splat read, and only while its campaign or package is the
one that the DM saw. Before separating notes or entries, check that the same files still claim the ID or
key. Count all files across folders. World offers to change World notes and the encounter finder
offers World notes and creatures. Both check every campaign file with that ID, including the
campaign’s own Campaign Package folder. If a registered package also has the ID, direct the DM
to Library. Library checks the open campaign and all registered packages for the ID and key.
It can also separate other kinds of entries.
If a copy arrived, moved or went away, show the current choice again. Check the name, kind, key,
ID and first heading against the ones shown. Keep unrelated comments. A confirmed repair gives the file
a new id and the name of the file. Each result names its file and has its own Undo. An Undo that is
refused keeps the result and says why.

## Campaign

On Packages, one line says what the page is for. The notices, the review and the content issues share one scroll
area above the lists. The package list and its entries take the height below them, and each scrolls in its own
column. No result moves the lists. The footer shows a refused act, then each chosen package that Splat cannot
find. A page with no lists to show (the load failed) puts its error
at the top, where an empty state starts. A blank page with its only message at the bottom looks as if it did not
load.

When a package prevents the catalogue from loading, name the package and the problem on Packages.
If the campaign file is sound, keep its normal status and let the DM rename the campaign.

On Link and folder and Rules and runs, show a failed settings read once with `Check Packages`.
It opens the campaign checks for repair or retry. On a failed refresh, keep drafts and identify
the settings as the last ones Splat could read.

**Content issues.** Show one fold with the count (`3 content issues to repair · 1 affected encounter`). A
missing entry counts once, whatever number of notes need it. Open the fold when a file cannot be read or
`Campaign.md` has a fault, and keep the DM's choice after that. Each issue offers its repair, and each repair
opens the file in Library, at the line that holds the link (`Repair Bridge Ambush in Library · line 14`).
For a missing NPC stat block, name the field and open the NPC’s Markdown at `splat_stat_block`.
An encounter row that needs one of two copies of a World note opens that copy in World by its path.
Campaign has no second editor. The inspiration rule offers `Choose in Rules and runs`. List the affected
encounters below; each opens in Lookup.

**A missing file or folder is a warning.** For a missing campaign folder, show its path once, with
`Choose the new folder…` and `Create campaign folder`. The second action asks first, with `Cancel`
selected. `Create empty folder` says it will not restore the notes. A folder above the campaign gives the folder
that holds its `Campaign.md`, here and in the form that adds a campaign, so no note goes above it. A chosen folder with
other notes of Splat is the campaign's own and stays, unless a separate package also sits beside the campaign.
In that case, Splat names the package and asks for the campaign folder. If a second campaign appears inside an
open campaign, Splat names its file and keeps its notes out of the open campaign. The other campaign
keeps its folder even while the open campaign’s own `Campaign.md` is missing. If a new note or copied note
would go there, Splat names the path and the campaign file that owns the folder. It leaves the files
alone. Any draft stays open.
With more than one `Campaign.md` that fits, or one in the chosen
folder that Splat cannot read, Splat names them and changes nothing. For a missing campaign file,
`Write <file> again` writes the copy that Splat last read at its last path. With no copy,
`Write a new Campaign.md` makes one with the default packages. The result and Undo name the file
and say whether Splat restored or created it. If a note uses
the destination, ask the DM to move or rename the note and offer `Try again`. If another note also
blocks the restore, keep the destination in view and name the other note separately. When the campaign
file is damaged, offer `Try again`. If Splat can identify
one file and read its text, offer `Repair <file> in Library` with its actual path, even after a rename.
The known campaign ID takes priority. If the file still has that ID and its `splat_kind` is
unknown, name the file and tell the DM to use `campaign`. Do this even on a first read or after
a rename. For a mistyped kind, offer repair only if Splat already knew this file as the
campaign in this window and it still has the same ID. Refuse a different known kind, such as
`item`, even if the ID matches.
Without a known ID, offer repair only for one visible file at the root of the campaign folder
with `splat_kind: campaign`.
Library checks again before opening it. If it no longer matches, ask the DM to check Packages again.
If Splat cannot identify a campaign in a subfolder, keep that folder’s notes separate.
If the open campaign has no other manifest, name the file and ask the DM to check `splat_id`.
Offer `Try again` and keep `Rename` blocked until Splat can identify the campaign.

**The choices.** The page opens on the first package. A package row shows the box, the name and the count. The
box includes the whole package, the name shows its entries. Only a whole package has a full tick and
`Whole package · 2,065`. When the DM ticks every entry one by one, the box stays mixed and the row says
`6 of 6 chosen`: a whole package also takes the entries that the DM adds later, a list of entries does not. The
list beside it counts entries in its kinds (`All kinds`) and nowhere else. Count
required entries separately (`5 of 6 chosen · 1 required`). Let the row grow so both counts fit.
The package's heading also says what the campaign uses.
`Clear <N>` on a list stops when other entries need all of it: `339 entries stay, because other entries need them.`
The package stays whole, so entries that the DM adds later stay included.

Each act writes `Campaign.md` at once, says what it did (`Using “Ash Wraith”.`) and has one Undo and Redo. It
changes the task of its own package and no other word: every label, link and line that the DM wrote stays. When
that task changed in the file since the page read it, the act or its Undo stops and says `The choice for “X”
changed in Campaign.md.` When Splat reads other words in the task of a package than it last read or wrote, the
history of that package ends. Two tasks for one package stop every act on it, with `Campaign.md has two tasks for
“X”. Keep one.` A task without an ID counts for a package only when no other registered package has that name,
also one that is away. Packages, the Library, Lookup and Encounters read the list by this one rule. When the name is
not clear, an act leaves the task and adds a task with the ID. Each act reads the package files again for this. While
Splat cannot use a registered package (its folder is away, or it has no readable package file or two of them), a
task without an ID has no known owner: an act, Undo or Redo for a package that the name can mean stops, changes
nothing and names the package that Splat cannot read. While a campaign note cannot be read, no act and no Undo
takes an entry away, because the note can need it. Splat reads the folder again for this check.

The kinds above the entry list are the Library's, with their counts. The heading holds `Choose whole package` and
`Clear whole package`. With a search or a kind, they act on the entries of the list and say how many
(`Choose 339`, `Clear 339`). The heading then counts the matches.

An entry that another entry needs has a lock in place of its box, and says `Needed by 13 entries`. Its tooltip
names them. A press on the lock changes nothing and says why (`Fireball stays: 13 entries need it.`), as does the
press that clears a chosen entry that others need. A larger clear says how many entries stay.

In the entry list, a click on a name or Enter opens Lookup, and Space or the box changes a choice. To clear one
entry of a whole package turns it into a list of entries and says that entries added later are not included.
For entries with one name, show the heading, fact or file that tells them apart. Give the same words to the
row, its box or lock, the result or refusal and Undo, including the question on another tab.
Below one reading measure put the detail on the next line. For a locked row
with a shared name, keep the distinction with the name and the reason below it. Keep the full path in the hint.
The F1 list instructions on every Campaign tab name the Packages tab.

`Included automatically` stands last in the package list, when it has entries. It holds the requirements that
the DM did not choose. Give entries with one name the same distinction as in their package.
A name opens Lookup, and the row's menu opens the notes that need it.

`Add package…` is the main act of the Packages header. It opens Manage packages in Library. A Library draft
blocks it.

`Open campaign entries` shows the campaign’s unfiltered Library list, also beside Lookup.
Keep the open editor’s draft with its entry. If its file changed, explain why the DM must
resolve that change in Library first.

**The review of imported entries.** List the changes that can apply first, each with a tick, then those on hold
with their reasons. Give each box the row’s action and identifying path. Enter and Space both tick or untick
an available change. A change on hold opens its file in Library when the check knows it. `Select all` and
`Clear all` act on every available change. Each list scrolls in place, so Apply stays in view. Say what Apply
does above the rows. It archives and removes the ticked unused notes now. A link with no note has nothing
to archive. When two changes share a name, give each link its saved destination in the row and the
checkbox. Use that same destination if Apply skips the change. Beside Apply, say why it is blocked.
With every row on hold, leave Apply out. After an Apply
that wrote only in part, name each unfinished change and its file in a warning that outlasts the success.
The rail counts the available changes (`4 to review`), and its count opens Packages. The
Campaign link opens the last tab in use.

### Packages

Campaign's `Add package…` focuses Package folder. Library's Manage packages focuses Name. Manage packages
holds three groups: Add a package folder, New package, and Your packages, each with `Remove from Splat`. New
packages go beside the last package in that list until the DM types or browses for another parent folder. The
line at Create says the full destination (`Will create …`) or why it is blocked. Creating a package opens its
first entry form. Discard in New package has Undo.

**A copied package folder** has the ID of the original, so `Add folder` is blocked: `Add it as a new package.`
The warning names the original and offers `Add as a new package`. That form takes the use box, the new name
and `Add package`. Start the use box off when the original is in use. Before Add, explain that only the
copied folder gets new IDs, keys and updated internal links. The box controls whether the campaign uses the
copy. Cancel keeps the typed name. `Add package` and Enter check the folder, ID and name of the copy
that `Add folder` found, also after a restart. If any changed, name the file and keep the form and
the typed name. A retry for the same package, folder and campaign keeps the name and the use box.
Keep unrelated edits in the files. Name the original folder in the warning and the destination folder
in the result, the offer to switch encounters and the Undo.
`Add package` writes new package and entry IDs, with one Undo for
all files: `Added “Ashen Reaches” in reaches/, with every entry chosen for this campaign.` The result also offers `Use the
copy in encounters`, which keeps roster names, counts, link labels and changes and has its own Undo.
Resolve each creature as it was before the copy joined the Library. Identify the files that changed and
the files that Splat could not read. While the switch stands, show `Undo source change` and remove
the offer to switch. After a repair, Undo restores the offer so the DM can include the repaired file.
Undo of the new
package refuses while a campaign uses the package, and names that campaign. Save the registration, the
copied files and the campaign’s choice together. If Undo cannot save settings, keep the copy, the choice
and any encounter changes intact for another attempt. Before Undo removes an entry ID, check saved
rosters, open and parked drafts and rows that Undo or Redo can restore. Name the roster or action that
still needs the entry. This applies to a copied package, Separate entry, a linked copy and a single
entry. Exempt only references the same Undo removes or restores to their previous IDs.

If a campaign appears inside
the copy, `Add package`, `Use the copy in encounters` and `Undo add` name its file and wait. An empty or
damaged campaign file still protects its folder until the DM repairs it or moves the campaign out.

**A package that Splat cannot find** keeps its last known name. Show one warning in Campaign's footer that
says where it was, and names up to three notes that need its entries, then a count. Splat searches beside the
known package folders. One match gets `Use this folder` first, and a package that the DM removed gets `Add it
again`. `Find the folder…` starts beside the old folder and checks the ID: `The folder <folder>/ holds a
different package. Choose the folder that holds Ashen Marches.` `Remove from this campaign` comes last and
waits while choices are unsaved. Recovery and removal have Undo. Only Technical details shows the ID.
Before writing an entry or undoing a change, check that the folder still holds the registered package.
If a different package has taken its place, name both packages and keep the draft or Undo.
Do not list the other package’s entries as part of this one. Undo of a recovery can restore a missing
location. If a different package is there, keep the working location until the DM moves it.
Check the namespace before adding or recovering a package. Moving the same package keeps its namespace.
If two packages use the same namespace, name both manifests. Explain how to remove one registration
in Library’s Manage packages without deleting its files.

`Remove from Splat` keeps the files: `Removed “<package>” from Splat. Its files stay in <folder>.` It names
the campaigns that lose its entries, and the encounters and groups of the open campaign that have one of its
creatures, saved or in an editor: `2 encounters lose creatures: Bridge Ambush and Shrine of Cinders.` Two of
one name have their folders. Name up to three in each list. When a list is longer, **Show all names**
opens the complete lists as they were at removal, including drafts. Keep that action in **Recent
actions**. Offer Undo in the result and in the list. Undo checks that the folder still holds the same package.

**A broken or deleted manifest** leaves the entries available. Campaign lists it as a content issue with
`Open <package> in Library`. Library offers `Write the manifest again` for a missing file and
`Replace with a basic <file>` for one that cannot be read, and warns that other fields will be dropped. Both
keep the registered ID and have `Undo write <file>`.

### Rules and runs

This tab and [Link and folder](#link-and-folder) each use one scroll pane and `kit::FormLayout`: two equal
columns when each has room for a reading measure, else one column in the same reading and Tab order.

`Save run settings` stays above the scrolling fields. Group initiative and inspiration first, then Difficulty
and House rules in play. Show the inspiration choice only when the packages have more than one rule. Under
Difficulty, say `Using the campaign party` or `No campaign party` above `Use a fallback party`. The fallback
applies only without a campaign party, but the DM can edit it at any time. Its steppers stay visible and
disabled while the box is off, and keep the last size and level when the DM switches it off and on. While it is
on, both numbers must be valid to save.

Say once above the fields why the page is locked. Choices that Splat could not read from the campaign
file show above both columns. Save replaces them when it can. If `Rules/Encounter Initiative.md` belongs
to another campaign, holds another note, has a duplicate ID or cannot be read or repaired, name the
affected files. Save keeps the initiative choice and the files as they are. The DM can save other settings.
An initiative edit keeps the whole draft pending until the DM fixes the rule. For an empty file, plain
Markdown or another note, ask the DM to restore the rule or move the file. For a damaged rule or duplicate
ID, point to Library.
Compare the draft with the rule once Splat can read it again. When the file
changed the same rule after the DM's edit, Save waits for `Keep my changes` or Discard. The reason that a
house rule note cannot be made stands beside its button.

In a conflict, name the sources of the current values. For initiative, name the selected rule note and
its package when it has one, or say when the default rule applies. For other settings, name the current
campaign file. Name both sources if both conflict. Use the campaign file name in the link to edit an
unread choice and any refusal to change the list of house rules in play.
If Splat cannot read `splat_in_play`, name the field and show dashes in the locked switches.
Keep the list as written and block making a house rule note. The DM can save other settings.
An unsaved switch keeps the whole draft pending until the list can be read again.
When both fallback party numbers have duplicate properties, name both in one message.

If a selected initiative rule has a bad parameter, name the file, the parameter and its value. Keep the
choice. Show `Unavailable` and dashes in the locked initiative controls. The DM can still change other
settings. If an initiative edit is pending, say that the rule needs a repair before Save.
Starting a new fight or carrying over a plan line that can name a fight waits for the repair.
A saved fight keeps its own initiative and can resume. Show the current choices after the next read.

### Link and folder

The first column holds the campaign's name and folder with `Rename`, `Open folder` and `Copy path`, then
D&D Beyond, then Session folder. The second holds the folders for runs, encounters and groups. Technical details
comes after both. Each block has its heading with its state and one action, its field with help, its save row,
and its own messages below. So a refusal or a warning never moves the field that it is about. The reason of a
failed change of the session folder stays until the DM changes the field, presses again or discards. A read of
the same files does not clear it. If the files in the question change, ask again in place of
the old refusal. Rebuilding Splat’s path index does not change the question. After an interrupted
move, count the remaining files again. Keep the recovery instructions above any new request
to check the files, even when the DM has put some files back. Technical details, folder errors
and conflicts name the current campaign file.

`Rename` acts in place, as in [Settings](#campaigns). Ctrl+S saves the form that has the focus. Only the form
that owns the key has a primary Save. An unsaved folder or rule leaves the other forms open, but the campaign
cannot change until the DM saves or discards it. A fight locks the page, with the one act that ends the lock:
`Pause the fight` for a live fight, `Close the fight` for setup and results.

Every folder field has Browse, which fills the field and leaves the change unsaved. A folder inside the
campaign shows as a relative path. The encounter and group folders must stay inside the campaign and outside
Campaign Package. They apply to new notes and copies; Splat moves no existing note, so the help reminds the DM
to update path links after a move by hand. The help of each folder starts with what the folder holds.

**Session folder.** Check the setting the DM edited against the current campaign file before saving
or moving. If it changed, name the file and the saved path. Keep the typed path. `Review saved folder`
opens that folder and asks again about its files. If it fails, keep the typed path and the review
button with the reason. Check the saved path again on each press. `Discard` opens it and drops the typed path. Neither
choice writes the setting. Change the field, Session list and Timeline together. When a switch has to
wait for other work, keep the edit, name the active folder and say why. If Splat cannot read the
setting or open its folder, Discard restores the active folder in the field. Explain why and offer
`Retry saved folder` in the message. Returning to the window or reloading keeps the active folder.
Retry reads the current setting and opens its folder without moving files or saving the setting.
If it fails or has to wait, keep the reason and the retry action. A new edit ends the offer.
If the old folder is missing, the DM can save its existing
new location without moving anything. Keep New session and Details drafts available while the folder
is missing. They can be edited or discarded. Saving waits for the folder. Reconnect Details by
session ID and keep the draft if the session is absent. A read error does not mean the folder is missing.

**Files that a change leaves behind.** Name both paths and count files and symbolic links separately in
the session folder. Check the files again on either choice. If they changed, ask again even when
the count is the same. Report the number of files moved.
Count each linked Markdown file or folder once. Even for a link alone, explain that `Save without moving`
shows files from the new folder. The session list skips linked files and folders. Templates, recordings
and the Timeline can still use links. Before the press, name the first link and tell the DM to move
links by hand. Disable `Move files and save` and leave `Save without moving` available.
An unreadable session file stops either change. Give paths from the session folder in both refusals.

The run folder counts saved runs, unreadable files, other campaigns' runs and symbolic links separately.
Name the first linked JSON file. The list and folder change skip link targets and leave links in place.
Check both files and links again on either choice. If Splat
cannot list the old folder, tell the DM to restore access and press F5. Keep the new path for retry.
If the old folder is missing, the DM can choose its new location. Both folders
disable Save until the DM chooses. Below Save, offer `Move files and save` or `Move fights and save`
alongside `Save without moving`. A second press on Save must never move files. A move of runs copies only
verified runs of this campaign, replaces nothing, saves the setting, and then removes the unchanged originals.
It says before the press that it has no Undo.

**D&D Beyond.** The link applies at once and has Undo. The picker names two campaigns with one name apart and
says why one is blocked. Splat reads the campaign list when the block first shows. Both the picker
and Settings keep the saved name while the first read waits. A successful read
that omits a saved link shows `Not in list` and its number in the picker and Settings. A listed campaign
with the same name also shows its number. The link stays on the saved number until the DM changes it.
Show `Refreshing…` while a read waits and `Refresh failed` with the last list if a read fails.
While signed out or after the sign-in expires, show `Not connected`, the saved name and a link to
Settings. This applies even if the last read failed or a renewal is still pending.

## World

### Lists and searches

World has two view tabs, **Notes** and **Canvases**. Notes has one list on the left and one pane on the right.
The list keeps its width, its search and its filters when the DM groups it in another way, and the open note
stays in its place. While the index loads, say `Loading notes…`. An empty World says `No world notes yet` and
`Choose a type or start with a plain note.` with **New** and a **Canvases** button.

Show **New** once, in the empty state or in the header. Its menu lists `Note…`, `NPC…`, `Location…`,
`Organization…`, `Event…`, `Storyline…` and `Generate NPC`. The ellipsis marks a choice that asks for a name.
`Note…` shows Ctrl+N. The [header](#page-headers) puts the views directly after the title, then the count of
notes, so the views keep their place when the count changes. After the count, `N notes need fixing` opens a
menu of notes with a fault. `N notes cannot be read` opens the one file, or a menu of their paths.

`Places | Types | Folders | Stories` says how the list groups the notes. **Show details** stands after it. It adds a
second line to each row with the place, the type and the summary, and leaves out what the group already says.

- **Places** nests each note under its current place. The group **No place** says **No linked place**
  when a note in it has a Place value. A press on the arrow folds the branch and a press on the
  rest of the row opens the note. The arrow keeps its own 24 px target. The tree is one Tab stop: Left folds a
  branch or goes to the parent, Right opens it or goes to the first child, and Enter opens the note. Fold and
  open keep the list in place.
  **Show only this place** in the menu of a place keeps the notes in it, and clears the search and the filters.
  A line under the search then has **Include nested places**, which adds the places in it, and
  **Show all places**, which goes back to the tree.
- **Types** has one group for each type.
- **Folders** has one group for each folder of the campaign that holds notes. A campaign whose notes have no place
  and no type and stand in two or more folders below the campaign folder, such as a vault from before Splat, starts
  with it. After that the DM's choice stays.
- **Stories** has **Journal**, grouped by the party's stage, and **Reminders**, which lists the notes that
  reminders name. A stage of the DM's own stands with the live stages, before `Set aside` and `Resolved`. With
  no note open, the first live story opens. A row shows the next open task, then falls back to the first
  reminder target, then the summary. **Show details** includes the summary once.
  A search finds each note here too. The notes that are not in the list stand last, under `Other notes`.

**Move a note.** Drag a row to a place, or choose **Move to…** in its menu or in the menu of its title. The drag writes the place in the
file of the note, and the pane keeps the note that is open. **Undo change to Place** takes it back. A place does
not go into itself or into a place that it holds. When the file has another place than Splat showed, name the
file and write nothing. The menu of a place has **New NPC here…** and **New location here…**.

Under the notes, one line that does not scroll has **Tasks and questions** and **Things to check** with their counts. Each
opens its list. The notes that Splat cannot read stand under `Cannot be read`, each with its cause. An unfinished
repair of a readable file stands under `Repair drafts`. Use `kit::FoldHeading` for each group heading that folds.
World keeps the open note, the group of the list, its details and its folds for each campaign, also after a
restart. The list then shows the row of the open note. World is the one owner of this place: the page history
opens only the page. A filter comes back with its campaign until Splat closes.

**Search and filters.** `Find a note…` reads names, aliases, paths and lines of prose. Exact names come before
prefixes, whole words, partial words and prose. Show the line that matched on the row's second line, with the
words marked (`kit::marked`). Enter opens the best name or alias. When two notes have the same exact name, wait
for the DM to choose, and show the type and path of each. For a search with no such name and no filter, offer
**Create “name”…**. The filter menu uses `kit::FilterBar`, and the search also reads terms such as `in:` and
`type:`. Opening a note or pressing **Show in list** opens its group, scrolls to it and widens a filter that
hides it with `Filter widened to show <name>.` Back, Forward and a return to a campaign keep the saved
filter. When a filter leaves out the open note, offer **Show open note in list**. When a filter chip leaves too little room, shorten the link to **Show in list**. When a search, story
view or place hides it, say `Open note hidden` with **Show in list**. The link has the full spoken name in both cases. The groups stand beside **Filter**. When the list has no room for the row they are a
drop-down, with **Show details** as its last choice. A filter moves neither form. `Journal | Reminders` has
its own line. An empty list says why: `No notes match “<words>”.` or
`No notes match. Clear the filters to see all notes.`

**Rows.** A row starts with the picture of the note, else with the icon of its type (`world::type_icon`). The
selected note has the selected fill only while its reader is open. Its words stay regular, so the name keeps its
width (`Row::only_words`) until the keyboard is on the row or its menu is open. Then `…` cuts a long name before
the button. An NPC who is alive has no status. For each other status, dim the name and show the
status at the right end, clear of `⋯`. The name comes before both: a status that does not fit beside the whole
name goes to the second line. Put a fault before that status. A status beside the name leaves the full
second line for the detail. A list narrower than 300 px has no pictures and no icons, so its names line up and
more of them are whole. A status keeps the room of the unsaved mark free, so the rows stay while the DM writes. A short detail follows the name when both
fit. A longer one goes on the second line. A row shows its first fault in place of
its detail: `Same note in two files`, `2 values not read`, `1 table fault`, `Place not found`,
`Place loop`, `Home base not found`, `Stat block not found`, `Group not found` or `File name differs`.
For an ambiguous link, put the count before the field name so a narrow list keeps it in view.
Use `2 matches · Place` or `2 matches · Relationship`. Several link faults are `2 links need fixing`.
The header count holds the same notes.
Folder groups show the path with a `/` after it, and notes directly in the campaign folder are under
`Campaign folder`. A middle click opens a note in Lookup.

### Canvases

**Canvases** takes the space of both World columns. The Session page shows the same canvases in its **Canvas**
panel, with the same cards, selection, position, edits and Undo. A canvas works before the first session.
On **Canvases**, count canvases in the World header. Keep **Canvas…** in **New** on all World views.

With no canvases, centre an example and **New canvas**. Offer Reload if the folder could not be read.
Centre the first hint on an empty board. Put the canvas names and **New canvas** in one row.
When the column is at least 610 px wide, put **Add note**, the card picker and zoom on that row too.
Double-click a tab, or press F2 there, to rename the canvas. Escape returns to the tab.
Right-click a tab or press Shift+F10 there for **Rename…**, **Duplicate…** and **Remove canvas**. The menu acts
on that tab.
After the removal of another canvas, the open one stays.
A link such as `[[Harbour.canvas]]` or `[map](../Canvases/Harbour.canvas)` opens the canvas. A rename changes each link to the canvas file too, by the
rules of a [note](#files-and-repairs). The result counts the files and names each one that keeps the old name.
Use tabs while they fit, then a picker at most 280 px wide. When Ctrl+Tab or Ctrl+Shift+Tab reaches
a missing board, leave the keyboard on the picker. Put a name error just under the name
field, which is at most 240 px wide. Say which name is taken or which character cannot be used.
The canvas menu has **Rename canvas…**, **Duplicate canvas…**, **Reload canvases**
and **Remove canvas**, which moves the file and its text cards to the [Trash](#files-and-recovery), keeps all
World notes and has an Undo. A name field keeps its words only while it
is open.

**Duplicate canvas…** makes a second file with the exact contents of the saved canvas and opens it. The name starts
as `Harbour copy`, or `Harbour copy 2` when that name is taken. The cards of the copy show the same World notes.
Save an open text card first, as for a rename. A draft that cannot be saved stays with the first canvas.
The copy has what the board shows. A change from another program that the board does not show yet stops it.
Undo removes the copy only while its file is unchanged.

**Text cards.** Double-click empty space, type, or paste plain text with Ctrl+V. When a new card at
the pointer would cover another card, it goes beside that card. With no card
selected, the first letter opens the card and is in it. A card shows its Markdown as a page, with links that open.
Keep the links when the card has room for only one whole 24 px line inside its padding.
On a short card, reduce the top and bottom insets equally to fit one Display heading.
Below the one-line threshold, show the caption.
The editor has the words as written. Each card, plain or marked, and its editor use the type of a note.
Right-click empty space or press Shift+F10 on the board for **Add text**, **Add note here…**, **Add group here…**,
**Paste** and **Fit**.
Double-click a text card, press Enter or choose **Edit text**. The pointer puts the caret at the word under it, also in a
table cell. An empty cell takes the caret in the cell. For a cell that its row does not have, the caret goes to the end of
the row. A card that shows only its caption puts it after the last word. A click on a link in the words follows
the link and selects the card.
**Done** or Escape closes the editor.
Give **Done** the primary fill. Keep its background opaque so card text cannot show through.
Beside **Done**, show the card’s own `Edited` until the idle save or Ctrl+S writes the words.
Show `Saved` after the write. Leave **Done** in place. An empty new card has no saved mark.
Ctrl+Z edits the words there. On the board it reverses one visit, including all automatic saves.
Name the canvas and the final saved words in the result and Undo. When a card, group or arrow
is out of view, Undo and Redo first name the change. Panning away or dismissing the result
keeps that check. The named Undo button acts directly.
An empty new card leaves no file change. Keep a local draft for unsaved words. Compare it with the file
before replacing outside changes. After a restart, let the DM choose what to keep.
If the draft has a place for a new card and the canvas has no such card, explain that saving
adds it to the current canvas. Offer **Discard draft** and **Add card** for those words.
Keep that place through **Keep draft** and Undo of **Discard draft**, even after an idle save.
When the canvas cannot be read, show the read error and the draft alone. Compare them only
after the file can be read again.
Name the canvas and the first words of the draft in the discard result and its Undo.
A **Review text** button shows one draft. Redo of another discard names the other
draft on the first press and discards it on the second.
Use the same size and text inset while editing, with room for at least one whole line.
Below 100% zoom, the editor stays at full size and **Done** shows the smaller card again.
Show the saved card. When a press on the board ends the visit, move the board only for a card that is
out of view. After a visit to a card that was there before, select the card and give it the
keyboard: on it, only the letter A acts, and draws an arrow. After a visit that made the card, in any way
and also through a review of its words, select no card and give the board the keyboard, so that the next letter starts the next card. Place that
card as if the last one were selected. A visit that a key or the menu opens has the caret after the last word.
End the visit before placing a note, choosing an Undo step, changing campaigns or closing.

On a text card, **Make a World note…** opens a name field with the first line selected.
Use the name for the note heading. If the first line already says that name, as text or a heading,
use it once. Keep the other words as written. With a different title, keep the whole card below it.
Resolve a draft of that card first. Replace the text with the note on the same card and keep its arrows.
One Undo restores the original canvas and removes the new note. Check both files and any new uses of
the note before doing either. If Redo fails, **Copy text** keeps the whole note, including its new
heading. A change of campaign folder ends the canvas history.

A new text card has the width of a note card. At each visit, fit its height to the lines up to 400 px
if the saved height is within 2 px of that fit. Keep a different saved size. Scroll long text.
**Duplicate** (Ctrl+D) puts copies of the selected cards in the next free space, with every field of the
first ones, the same places to each other and the arrows between them. A note has one card on each canvas, so a
selection with a note card has no copy. Hold Alt during a drag to drop copies: the cards stay, and frames show where
the copies land. Alt counts at the release.

**Copy card** (Ctrl+C) and **Cut card** (Ctrl+X) take the selected cards, or a group with the cards that move with
it, and the arrows between them. The clipboard holds the words of the cards from top to bottom, for a text field or another
app: the text of a text card, and the name of any other. Beside the words it holds JSON Canvas text with every field, which only
Splat reads. JSON Canvas text from another app makes cards too. **Paste** (Ctrl+V)
puts the cards on the open canvas, with the lead card selected and one Undo. They go to the pointer if they cover no card there, or else in the next free
space. A canvas keeps one card for each note: when it has a card of a pasted note, name the note and join the pasted
arrows to that card. When it has them all, add only the arrows that are missing between them, and select the cards.
Each existing arrow matches one copied arrow with the same start and end, heads, label, sides, colour and other fields.
The arrow IDs can differ. An omitted head setting means the JSON Canvas default. Keep parallel arrows.
Follow the single head for direction. With two heads or none, use file order.
When all the notes are already there, give the keyboard to the first one in clipboard order whose title is visible.
If none is visible, show the first one.
Two cards of one note in the clipboard become one. When only one card has a note ID, join them
only if the file still has that ID. Otherwise keep the missing card and its arrows for **Reconnect**.
A cut takes the words of an open card too, and its Undo
brings the cards and the arrows back. Other text makes a text card. The
three keys also act while a tab or a tool of the canvas has the keyboard, so the DM can go to another canvas and paste.
In a text field they act on its words.

**Add a note.** **Add note** becomes **Cancel** while the picker is open. Put it in free space to the
right of the selected card, with 120 px for the words of an arrow or else with 36 px, then below it, then as close to the middle of the view as possible. If the view
is full, pan to show the picker. Cancel reverses that pan until the DM pans or zooms. The new card takes
the picker's place. For a note with words, it takes their height, up to 400 px. It keeps room for four
lines, so that it opens in place. If it would cover another card there, find free space for its height, except at a
point that the DM chose. A created note starts at 280 px. With the picker open, double-click empty space to place it there. Keep the picker inside the
view and use the accent outline only when it stands at the chosen point. Mark a note that is
already `On canvas`, and go to its card when the DM chooses it. Only a unique best name is chosen before the DM
presses Down. With no matches, Enter creates a plain note for a valid unfiltered name once the index is current.
If the latest read failed, the empty search says why. Choose **Create note** to create it anyway.
An interrupted search waits with its canvas until the DM places a card or presses **Cancel**. With
a name in the field, offer **Create note** for a plain note and a menu of World types, with the same place
picker as the World form. In World, Ctrl+N opens **Add note**, or **New canvas** when there is none or a note
waits for a canvas. That note is then the first card. An open **New canvas** form gets the keyboard and keeps its
words.

A World note's menu names the canvas in **Add to canvas**, and **Choose canvas…** offers another or a new one.
**Add to canvas** is also in Lookup, in the menu of a row and of the open note. A board on screen stays there, also
beside a session draft. From another page, the canvas opens in World as a canvas link does, Lookup keeps its place,
and Back returns. When the canvas has the note, go to its card. A form with an unsaved name comes first.
Drag a World note from the results of Lookup to put the top left of its card at the pointer. A section brings its whole
note, also when the heading occurs twice and no link can name it. If another note took the file, add no card and say
that it changed. Outline the board only while the note can go there. A release anywhere on the board counts, also over an open
text card, a search or an arrow that waits for its card. Those end as for **Add note**, and keep their words. The
words of an open note take the drag as a link. After another release, say why no card came. The keyboard and Undo
are as after **Add note**.

**Cards.** Use the raised card surface with a quiet edge, and keep the accent outline for selection. Show the
title, the type, the Place and the prose. Show a quiet **Set place** only on selection for an empty Place.
Show the full name on hover when cut. After a drop on the title, wait for the pointer to leave first.
Leave the shortcuts in **Keys** (F1). One click selects the card.
A double-click edits it at the words under the pointer, and so does a second click in a row on its words, however slow.
After a key, a drag, a link or a press on anything else, the next click only selects the card and gives it the keyboard, because
the DM can want its keys. A quick pair on the selected card opens the editor and does not also select a word.
A card too small for its editor opens in World, so it needs the double-click. Enter on the title gives the keyboard to the editor,
and **Done** or Escape returns to the title. The card owns its place and its arrows. World owns the words of each note.
The wheel over a card scrolls its words, then the board. The card needs no click, and any selection stays.
A card that another card covers under the pointer does not scroll.
Each card keeps its scroll place after a click elsewhere, a pan or a page change, until the canvas closes.
Tab reaches the words of the one selected card for the reading keys.
A card scrolls through the first 4000 px of a note, and the editor has it all.
**Open in World** opens that exact file,
and Back returns to the card. Show **Insert link** only beside the session draft.

**JSON Canvas.** Draw each item at its saved position and size. If the fields leave fewer
than four lines for the editor, or a file card is narrow, show its title and type, then as many
whole lines of the note as fit. Enter opens the note in World. On a small card for a missing note,
show `Missing note` in place of the type when the line fits. Give the three blocked copy commands
one reason above the group and include the reason in each command’s accessible name.
Keep all note actions and a row for each arrow in the menu at every size, including **Reconnect** for a missing
note and **Insert link** beside a session draft. Larger cards also show shortcuts. Draw groups behind
their contents. Keep web links, pictures, other files and references to part of a note at every zoom. The DM
selects, moves, resizes, duplicates, joins and removes them as the other cards, and the file on disk stays. They have
no words to edit and no Reconnect. The first click on a picture selects its card, and a click on the picture of the
selected card opens it at full size, so a double-click opens it too. Shift+click and Ctrl+click change only the
selection. A click on a web link opens the page and selects the card. A drag of the picture
or the link moves the card. Pictures and group backgrounds use exact campaign paths.
**Card colour…**, or **Group colour…** on a group, offers the six JSON Canvas colours and **No colour**. Use the
title or border of a group.
Keep an imported RGB colour until the DM changes it. Keep the colour visible inside the selection border.
**Group** in the menu and the bar of several cards puts a frame around them, behind them and over a group that has
them all, and asks for its name. Double-click the name of a group, press Enter on the group or choose **Rename
group…** to edit the name. **Add group here…** in the menu of the board adds an empty group. If its frame would take
in a card there, it goes to free space. The arrow keys and Shift+arrows move the group that has the keyboard, with its
cards. A group is never selected. Click its name or its border, or go to it with a key or **Find a card**, to give it
the keyboard. Where groups overlap, a name goes before a border. Then drag an edge or a corner, or press Ctrl+Shift
and an arrow key, to resize the frame. The cards stay. The handles lie outside the frame and under the cards. **Remove
group** (Delete) takes away the frame and its arrows, and keeps the cards. A group is a plain JSON Canvas group, so a
card is in it only by its place. Drag its name to move the frame with each card that lies wholly inside it, as one
act. A drag on the border or on the ground inside pans the board. Shift+drag of the name selects cards, as it does on
the board. An arrow that crosses the name takes the click and the drag there. A new group moves the view as little as
needed to show the place of its name, and the bar of the selected cards leaves the name of a group free.
Add note leaves space for all these items. Ctrl+Alt+arrows work on every item.
Tab into long text to use the reading keys.

Drag an edge or a corner of the selected card to resize it, or press Ctrl+Shift and an arrow key on the title. The
opposite edge stays. The handles lie almost wholly outside the card, so its title, its words and its scroll bar stay
clear, and each corner has a mark. Where a handle lies over another card, that card keeps its press and its cursor. The
resize cursor shows only where a drag resizes. Save the size on release. Escape cancels a drag.
While the DM drags a card, its edges snap to the edges of the other cards in view within 6 px, and its middle to
their middles. A group snaps to groups, and an edge that the DM resizes snaps too. Show a line where they meet.
A dragged card also snaps to a gap: 36 px, or 120 px at its side, as a new card gets, the gap that its row or column
has already, and the middle between two cards. A gap is between two cards of one row or column with no card in it.
Show each of these gaps with a line that has a mark at each end, so that it does not look
like an arrow. Several cards snap by the frame around them, by its edges that show. At a low zoom, a card
that is drawn larger than it is snaps by its left and top edges only. A card whose open editor is not at its edges
does not snap, and nothing snaps to it. Ctrl
turns the snap off, and Shift keeps the drag on one axis. **Align…** in the menu of several cards lines up their edges
or middles, or spaces three or more evenly, with one Undo.
Drag a card to move it. While editing a note, drag its title. Pan past the outer cards by dragging empty
space. Holding a card within 40 px of an edge scrolls the board. Shift+click or Ctrl+click adds or removes a card
from the selection. Shift+drag on empty space adds the cards that the box touches to the
selection. Shift+click or Ctrl+click there keeps the selection. Ctrl+A selects all cards, but no group. A drag,
an arrow key, a resize, **Card colour…**, **Duplicate** or Delete acts on the whole selection with one Undo. With
several cards selected, the menu has only actions for all of them. Save a move on
release and cancel on Escape or a release outside the canvas.
Give the board its canvas name for a screen reader. When the board has the keyboard, leave its edge
plain. On a populated board, show **Type to add a text card** by the controls only while typing
would start a card. Use **Type for a card** in a narrow row. Keep the controls and board still
as the hint comes and goes. Keep the focus ring on individual cards and arrows. Name each card as in **Find a card**,
including a folder or number for equal names. Use that name in the hints for **Remove from canvas**,
**Cancel** and **Show selected card**. Links in a text card have their own Tab stops.
While a link has the keyboard, the card leaves the keys to the link.
Tab visits each card and then the arrows that leave it. Press Space to select a focused card. Delete, A and movement
keys require the selected title to have the keyboard. Arrows move the card. Shift+arrows move it five
steps. A draws an arrow and Delete removes the card. Ctrl+Alt+arrows go to the next card. Shift+F10
opens the menu. Holding an arrow key previews the move and releasing it saves the move.
The note card menu has **Copy note** (the full Markdown with unsaved edits), **Copy note
file**, **Copy note link** and **Remove from canvas**. To remove a card removes its arrows and keeps the note.
Clear the selection and give the keyboard to the board. A second Delete does nothing. Give the card name or
the number of cards and count the arrows in the result. For Cut and Remove, use the pre-change name from
**Find a card** in the result and Undo. Count both incoming and outgoing arrows, including on a group.
A group rename names the saved group. An arrow result and its Undo identify both ends of the arrow,
its direction, number and label. Use the saved arrow after an edit and the original arrow after removal.
Show only the last result for each canvas.
For a move or a discarded text card draft, put Undo beside **Find a card** or the zoom controls.
Keep the board’s height and the words on a selected card clear while the DM compares cards in the list.
When the DM edits a text card, hide the earlier toolbar Undo until the visit ends, even after an
automatic save. Keep **Undo discard text** in **Recent actions**. Opening a card to read it
leaves the toolbar Undo in place.
When a form takes the place of the toolbar, show the draft action in a message. After a change to
this canvas or a switch to another one, keep the draft in **Recent actions** without showing its
message again. The named Undo restores the draft without undoing later edits.
When a new note and its
card share an Undo, show the creation result once. Keep the separate card Undo after an edit.
Ctrl+Z and Ctrl+Shift+Z step through the campaign history, including earlier moves on the same board.
Undo and Redo exchange the whole canvas file. Check each path for the expected words or absence,
including both names of a rename. A later write that was undone does not prevent the exchange.
Keep an outside edit and name the file on refusal. After a rename, keep the saved name for
**Copy text**. For a text card or label, keep the last saved
words for **Copy text**. For a paste or a card duplicate, include all added text, links, group names
and arrow labels, even when only arrows were added. Separate the values with a blank line.
The DM can retry Redo after restoring the file while the original tab is open.
Undo of creation holds the original tab until Redo restores it or fails. If it fails, keep the
unfinished arrow labels from that tab for **Copy text** in **Recent actions**. When the original tab is
gone, offer only the copy, even if a new tab has the same name and contents.
A refresh that finds a changed file
ends the result without a message. When a card disappears, give the board the keyboard only if that
card had it. Escape on the title and a click on empty space close the editor, keep the draft and
clear the selection. Allow up to 4 px of pointer movement for a click. A pan keeps the selection.
After a rename, a change of Place or closing the editor, return the keyboard to the visible title or the board.

A card whose file is gone says `Check the note path` with **Reconnect**. When a moved note has the same ID,
write its name in that search and wait for the DM to choose. If the card is gone or its file or note ID
changed during the search, close the search and name the changed canvas. Keep other changes to the board.
As in **Add note**, choosing a note marked `On canvas` goes to that card. Leave the missing card
and the arrows of both cards in place.
Never find a card by its title alone: two files can share a name.

**Arrows.** A small bar beside the selection holds **Draw arrow** and **Remove from canvas**. Keep it
in view when the card is partly outside. Keep the selected title and focus ring clear.
When a single card fills the view with no room on any side, put the actions just below the board.
If an arrow label is in the way, look above and below it. Prefer a position clear of other card
and group names. For several cards, show the removal count at the group.
On hover or selection, show a dot at the middle of each edge of a card, where a new arrow starts. Every dot is
at the same distance from its edge. Show it where a 24 px target fits clear of controls, other cards, the names
of groups and the words of arrows. Reserve space for words that appear on hover. An arrow at the middle goes under
the dot: a click there selects the arrow, and a drag draws a new one. Drag from a dot to preview an arrow
from that side. Mark the top card under the pointer.
Only the title and border of a group count. Drop on another card to save an arrow without a label.
Drop on empty space to open **Add note** there. The card menu’s **Add linked note…** opens
the same picker and draws from the side with most room. Save a new card and its arrow together. If the note
is on the canvas, link to its card. Undo leaves the note in World. Escape cancels the drag.
With an arrow, the first choice of the picker is **Text card**. It opens the editor of a new card at that place,
and the words in the search are its first text. **Add linked text** in the menu of one card opens the editor at once.
Beside **Text card**, show the starting card, as in `From Mara Venn`. Include it in the search field’s
spoken name. Keep the note in the results as **Starting card** and skip it when choosing a target.
Show the line to the new card before the first save. If the first card is gone by then, save the words without an arrow.
A new card that the DM empties before the visit or its draft ends leaves the board with its arrow. If another
program changed that card or added, replaced or changed an arrow on it, the card stays. The local
draft keeps the card and arrow it wrote. Without that record, it leaves the card in place.

On a board with one card, **Draw arrow** in the bar and menu and the A key all say
`Add a second card first.` Keep **Add linked text** and **Add linked note…** available.
**Draw arrow** becomes **Cancel**. A line follows the pointer until the DM chooses a target. A on
the selected title or the keyboard on **Draw arrow** opens the card list in that bar, and no line shows. Escape or a click on empty
space cancels. Put the optional label field near the target. For a new arrow, **Start side** offers
**Automatic** and the four sides. Keep typed words if the file changes.
Say when the arrow is gone. If an arrow label or group name changed outside Splat, show the
outside words under the field and change Save to **Replace label** or **Replace name**.
Keep that warning as the DM types. Enter and the button check the file again before replacing
the displayed words. A further outside change needs a fresh decision.

Draw a curve from the sides in the file, or the facing sides, in the file colour or muted ink.
Save both sides of a new arrow. Use the side the DM chose or dragged from. Otherwise choose facing sides.
Omit the arrowhead for `toEnd: "none"`, and draw one at the start for `fromEnd: "arrow"`. Its name has
`→`, `←`, `↔` or, without a head, `–`. Use the
accent for the selected arrow, the one under the pointer and the arrows of selected cards.
Use a dashed accent outline on both cards of the arrow under the pointer. When the pointer
leaves, outline the ends of the selected arrow in the same way. A selected card always keeps
its solid outline, even at the end of an arrow. An arrow with a colour
of its own keeps it then, inside an accent outline, also while an end moves. The label takes the accent. Separate
parallel arrows. Centre the label on the curve in Small at every zoom, including Fit. If it covers
a card, look along the curve for a gap that fits the label. If none fits, keep it near the middle,
clear of titles. Try just above or below the curve if needed. Move the target with the words.
When the curve is shorter than the label and arrowhead together, show the label only on hover
or selection. Keep a revealed label visible while the pointer crosses the gap to the words and rests
on them. For hover and clicks, visible words take priority over another label’s transparent margin.
Where only the margins overlap, the revealed label takes priority. A press in the gap still acts on
the card, arrow or board under the pointer.
Keep a 24 px target on the curve, even when a label appears elsewhere on hover.
Click the line or press Space to select it.
Show a ring near each end of the selected arrow, past the dot of the card. If the arrow is too short for both, its
ring takes the place of the dot. The arrow under the pointer shows its rings only where they fit past the dots and cover none, so
a drag from a dot always draws a new arrow. Show the direction
inside each ring at an arrowhead, also during a drag. Leave room for both targets when placing a short label.
Try the space beside a vertical line when the cards are close together. A long label can stay
between the cards when only the transparent margins of the targets reach it. If it hides a ring,
try above or below, clear of titles and other labels.
Drag a ring to another card,
or to another side of the same card, to move that end. The line goes to the side nearest the pointer, and the drop
saves that side. During the drag the dot and the label stay with the line, inside the board.
The other end, the label and the colour stay. On empty space, on the card of the other end or
after Escape, the arrow goes back. When no ring fits, keep the words clear of the arrowhead.
Hide the dots when the arrow is too short for two 24 px targets, and a dot
that would cover any arrow’s visible words or a dot of the selected one.
Double-click or Enter edits the label. The bar and menu also offer **Go to target** and **Remove arrow**.
Hide the bar while the arrow menu is open. When the middle of the arrow is out of view,
place the bar and the keyboard menu beside the same visible part of the curve.
In the menu, **Move start…** and **Move end…** name the card at each end in file order.
Choose a side, then a card from **Find a card**. Leave out the card at the fixed end.
Allow another side of the same card. The move saves and undoes like a drag.
Name the target in the menu and the bar’s hint. With one head, go to the card it points to.
With two heads or none, go to the second card in the file. Back returns to the other card.
Use this same direction for the outgoing arrows of each card and their Tab order.
**Reverse** in the menu swaps the ends with their sides and keeps the label.
**Arrow colour…** opens the colours of **Card colour…**. **Heads…** offers **One end**, **Both ends** and **No heads**.
A tick marks the present choice. An imported RGB colour has no tick and stays until the DM picks another. A single head
at the start also counts as **One end**, and choosing that leaves it there. From both ends or none, **One end** puts the head
at the end. Write only the field that changes, and leave out a JSON Canvas default. The arrow stays selected
and shows its new colour at once. If the file changed outside Splat, write nothing and say so.
The menu of one card or of a group has one row for each arrow that leaves it, such as `Arrow to Old quay · Holds…`.
Use the names, folders and numbers from **Find a card** for both ends. Number equal arrows to the same card
separately, as in `Arrow 2 to Old quay…`. Use the same number in the keyboard name and above the label field.
The row selects the arrow and opens its menu. If no part of the arrow is
in view, first move the board as little as needed. Escape leaves the keyboard on the arrow.
Delete removes the selected arrow. An arrow keeps its identity only while its ID and both ends match, in either direction.
When Splat moves an end, also with Undo, the selection and the unfinished words stay with the arrow.
Escape, a click away or leaving the page closes the field. Keep unfinished words with each arrow on
its open canvas. They follow a rename in Splat and return with Undo after a removal. If a reload
finds the file gone, its unfinished labels go with it. **Resume label** opens the last changed label,
even if the arrow has gone.
**Cancel** discards those words. Escape without a field clears the selection, and the board has the keyboard.

**Move around.** Keep one position and zoom per open board, shared by World and Session. Only a pan, zoom
or deliberate jump moves the view. **Find a card**, a link, Ctrl+Alt+arrows and Back or Forward go to a card.
Back and Forward return the keyboard to a group without selecting it. Their menus and hints use the
current names from **Find a card** on each visited canvas, including folders and numbers.
List each card's name and type on one line. Use World's folder names to tell equal names apart.
Keep paths searchable. In both the list and the arrow target picker, call blank groups **Unnamed group**
and blank cards **Empty card**. List the cards from top to bottom, then left to right on each row.
Number equal names in this order before filtering. Keep the folder and number visible after a cut name.
Opening the other page goes to the selected card with the least movement needed.
When the selected title is out of view, the return button in the bar goes back to it. Reserve its
space so the other actions stay still. Show a newly added
card if it is wholly outside the view. Leave the board still for a drop, an edit, Escape, Undo and a
change on disk. At the edge, bring the open editor inside the view. Keep the other cards in place.

Drag empty space to pan, or drag with the middle button anywhere, also over a card. A middle click on a link
still opens Lookup. Ctrl+wheel and pinch zoom at the pointer or the centre of the gesture.
Zoom keys work anywhere while the board is visible, except in a text field, menu or dialog.
When a control disappears, the board takes its keyboard. A restored card takes it if its title is visible.
Ctrl+plus and Ctrl+minus step the zoom. Ctrl+0 or the percentage button restores 100%.
**Fit** or Shift+1 includes outward curves and shows the whole board up to 100%. Shift+2 does the same
for the selected cards or the group that has the keyboard, and puts them in the middle, with room for their actions or handles around them. Keep card actions available at every zoom.
As space runs out, show the title and type, then just the title. Keep targets at least 24 px.

An Undo of an added card keeps the note. Redo first checks that its file still exists and a typed note
still has the same ID. An Undo of a new note also removes its unchanged card, and refuses when
another canvas uses the note. A rename in World updates the file cards and the text cards on every canvas.

### Storylines

A story has a **Party status**: `Lead`, `Pursuing`, `Waiting`, `Set aside` or `Resolved`, or the DM's own word.
The DM writes each reminder as one bullet under `## Reminders`, for example `- [[Court]]: Ask about the seal.` A
reminder is a private prompt. A change of the status leaves it alone. While the sections of a new story are
empty, explain what belongs in each one. Keep that help out of the note.

The story, the note that the reminder names and the current scene all offer **Log outcome…**. A story keeps its
choices in one menu beside **Add to Log**. On another note, show up to three reminders and put the rest in
**More reminders**. A live scene shows one, with **Next** at the start of its row so that a long reminder cannot
move it. Include the story, the target and the prompt in each accessible name. When the link names no note or
several, say how to fix it beside the prompt. The story still offers the outcome.

**Log and clear** adds the DM's account to the story's Log and removes that reminder, in one write with one
**Undo log and clear**. When that exact reminder is not in the file, write nothing and say so. Keep its block ID
on the Log line. Then return to the note where the action started.

In a session, **Make storyline…** in the scene outline takes the open task at the cursor, starts a story with
its words and adds a link to the story after the task.

### Note reader

The title has the note's actions beside it, or under it when both do not fit: **Start fight** or **Add to
fight**, **Add to encounter…**, the pin for the DM screen, **Add to Log**, **Log outcome…** on a story,
**Sections** and the file menu `⋯`. The actions wrap as whole buttons and the menu stays beside them. Keep the unsaved mark last. A note that the
DM cannot change has its kind line under the name. With no run open, only a note with a stat block has the button
**Start fight**. Another NPC has it first in `⋯`.

**In Lookup** the DM reads. The header has the name, the type, **Sections** and `⋯`, and it stays while the note
scrolls. Under it stand the values that say who or what the note is, small and muted, with their links. Then come
the other actions and the text. **Edit fields** in `⋯` shows the controls of World's reader in the line of the
values, with **Done** at its end. Done, Ctrl+S and Escape beside the fields end them, and the keyboard goes back
to `⋯`. An open field shows the controls too. Lookup's `⋯` has no commands that move, rename or delete the file.

**Sections** shows the word count, the lines that match the list's search and the note's headings. A search row,
a question and a connection open the note at their passage: open the folds above it, mark it for a moment and
put the caret there without a selection. When the source changed, say
`The passage changed. Search the note again.` For a missing heading or block, name it.

**The order.** Under the title stands one line with the type and the values. Then come an open Log line, the
note's own faults and its reminders, then the text, and last the connections when they are short. An empty note
that the DM can edit shows the editor's hint. An empty note that the DM cannot edit says `Nothing written yet.`
A plain note's front matter waits in a closed `Properties` section, because Splat does not write it.
For an unclosed list or group, point to the line with its opening bracket and say how to close it.

**Values.** The line uses the pane up to `LIST_MEASURE`, with room beside it for a portrait.
It wraps, with `·` between the values. The type is first, then who or what the note is, its
status, its place and its links. A category, an occupation, a species, pronouns, a status and a place say what
they are, so they have no label. A relationship that gives its own word and a linked name also needs no label.
The other values have a muted one. Show the values that the note has. Keep **Add field** beside the last
value when they fit together. Its menu starts with **Edit text fields** and has the unset values that the
type offers. Values that the DM wrote on another type stay.

**The picture.** `ContentIndex::picture` gives it: the one that the field names, else the first in its text.
A person has a round portrait of 72 px at the right of the title. A place has a banner over the
title, as wide as the text and 160 px high. Another note has the picture at the right of the title.
A press opens it full size. The list and the link card show it too. **Add field** has **Choose portrait…** (map,
emblem or image for another type), **Paste portrait** and **Portrait path**. A picture file that the DM drops on the
title does the same. While the file loads, the DM can keep working. If the reader leaves the note or the
picture field changes, Splat cancels the import. It says why in the pane or, if the note is no longer
there, in the window’s result line. A second request for the same field leaves the first one in progress
while the visit and the value stay the same. Moving Lookup between its tile and the side panel keeps
the same portrait field. Splat says which request to repeat. A refusal leaves no copy.
A file from outside the campaign goes beside the other images of the note. Undo leaves that copy.

**Relationships.** Each one shows its word and a link to its note. In values and Connections, follow the name
with the status in brackets. Omit an empty status and `Alive` for an NPC. Separate links in a value with commas.
**Add field** → **Relationship…**, or **Add relationship…** in the menu of the value, opens a field for the
word and a picker of the notes. The choice of a note
saves it. The menu also has `Remove <word> <name>` and **Relationships as text**, which opens the words of the file.
The result names the source note and uses the reader’s names for the linked notes, including the
folder when names repeat.

A press on a value changes it in its place. The field keeps the space it opened with until the new words
need more room. It can then grow to the form width. The text below moves only when the line wraps.

- Words become a field. **Status**, **Priority** and **Visibility** open a menu of the usual words first, and
  **Other…** opens the field. Visibility has no other words. **Clear value** comes last while there is a value.
  The words for Status come from the type: an NPC is alive, dead or missing. A press on the word that the note
  has writes nothing.
- A link stays a link. The button after it, `Change <label>`, chooses another note.
  Its caret and the one after a value such as Status have the same size and gap.
  The last status or warning after a link keeps the link’s `XS` inset before the caret.
- A link that names no note is `⚠ <name> · Not found` in the warning tone. It keeps the name. In a value of
  one link the name is a link: a press opens the choices with the name in the search and Create at hand.
- A link whose name several notes have is `<name> · Several notes have this name` in the warning tone. A press on
  it gives the choice. The World list gives the number of matches for that link.
- A place that matches several notes says `<name> · 2 matches. Choose one.` and lists the files, each with
  **Always use this one**, which writes the path.
- A value that Splat cannot read is `not read`. The warning names the field, the line and the repair, and only
  that value's button is blocked. The other values stay editable.
- An empty optional link is an unset one and gives no warning.

**Change a link.** The button opens a `kit::Picker` under the value with the notes that can be chosen: creatures
for Stat block, and locations for Place, Home base and the other places. The campaign's own types, such as `region`,
come after the locations under **Your own types**. A value that takes a group has the organizations first, then the
rest under **Other notes**. A search keeps the two parts. Enter takes no note of the first part while another
note has a better name or the same name, also when only a part of it is typed. **Clear value** comes last while
there is a value. **Add member** leaves out the members. A new note for a place has the same rule as the list: a location or a note of the campaign's own type.
With words in the search, offer **Create** with the field's type. Show the full folder and file name before
Enter creates the note. Offer **Create by type…** for another type. That form shows the path, the template
and the place, and only **Create and link** writes. World and Lookup share one
form per campaign and source note. It stays in memory until creation succeeds, the DM discards it or Splat closes.
The reader can follow the arrows. The source keeps its Unsaved mark and shows the same form on return, also
after a rename. If the source goes missing, the footer offers to copy the name or discard the draft.

The button of a list opens
a menu with **Add another…** and `Remove <name>` for each link. An open menu keeps each row with its link when
the file changes the order. A write to a list keeps the raw text of the other
links, and refuses when the list changed since the DM saw it. One plan (`Creation` in `src/world/creation.rs`) says what
**Create** does: the file, the link, or the reason for no note. The search, the form and the write read it. It refuses a
place loop, also through a link that finds the new note, and a name that a note has as its name or alias. The
search then offers no **Create by type…**. When a link of the value finds no note and its target is the new one,
Splat makes the note and keeps the words of that link. Else the value, its Log line and the new note have one
Undo. Give back the linked form on Undo, including a name typed in the picker unless the original
link already keeps that name. If the source has a new linked form, keep it and both files until the
DM creates or discards that form. In both cases a later change of the note with the link ends the Undo.

`part_of` is **Member of** on an NPC and **Part of** on other notes, also in the Log and in results. An
organization shows **Add member** also with an empty list. It writes the NPC's Member of, and the result shows
on the group.

An edit that changes a saved value sends its result to **Recent actions**, where Undo still checks
the file. This applies to a draft in that field and to an outside change to that value. Opening a
field or changing a different draft leaves the result in place.

**Change words.** A field opens with its words selected. It saves and closes on Enter, on Ctrl+S, on Escape and
when the keyboard leaves it. The keyboard goes back to the value, or to the text when the DM was writing there.
While the DM types, the field saves after two idle seconds or ten seconds from the first edit. During play, no
timer saves a Status, because it also writes a Log line. The change has an Undo, so the field has no Save
button. **Edit text fields** opens every text value under the line, with one **Done**. Done and Enter in a field
close this form. Ctrl+S and Escape close it from each control of the pane, and the keyboard goes back to
**Add field**. In the text of the note, Ctrl+S saves the text and the first Escape leaves it. The form in
another pane stays open.

In World and Lookup, a text field without preset choices has a drop-down when the campaign has
saved values for that field. Open the arrow to see the saved spellings. Type in the field first
to show only values that contain those letters, ignoring case. The DM can still type a new value
or undo a choice in the field. For tags and aliases, a choice completes the item at the caret.
When that item is intact or came from a choice, show all spellings and append the choice.
This holds through an edit to an earlier item and a timed save. When only this note has the spelling
just saved by the timer, offer a longer match first. A relationship suggests its name and leaves
the note to the DM.

Words that cannot be saved stay in the field. The reason stands under the line, with **Discard**, which has an
Undo, and **Save**. This is so for a relationship without a link, a failed write and words that came back after
a crash. Words that came back wait until the DM changes or saves them: a press of Tab or Escape does not send
them, and neither does another field. When the file holds another value, say so there, with **Use disk version** and **Overwrite with my
draft**. Only that value waits.

While a session is played, a change of Place, Home base, Member of or Status also adds a line to the note's Log,
such as `Place Ashfall Keep → not set.`

**The Log.** `Add to Log` opens one line, named `Log line for <name>`, with the stamp of the session and day
before it and the last two lines of the Log under it. When no session is in play, the stamp has the last
session that was played. A press on the stamp takes the session and day of the moment, or removes them. A scene's line keeps
its scene's session. The first typed words fix the stamp, so a line that waits keeps its date. There is one exception:
when a sync puts another session at the old link, the line takes the session and day of the moment. **Add** or Enter
writes the line at the end of `## Log` and makes the heading when there is none. Escape closes an empty line
only. A line that the DM did not add waits through a page change and a restart. A new line opens in front of it
and **Next Log draft** goes to the next one. The same reminder opens once.
When an unfinished Log line blocks Undo, name its file and the reader that holds it, World or Lookup.
If Redo fails, keep the complete line for **Copy text**. A retry checks the same note and restores
the original stamp. A reminder and its outcome still change together.

**Type.** The first value is a menu that acts at once and has an Undo: **Change type**, or **Give this note a
type** on a plain note. Keep the ID, the path, the text and the other values, also those that the new type does
not offer.

**Faults of the file.**

- When the file and the note have different names, offer `Rename the note to <file name>` and
  `Rename the file to <name>.md`. A rename never replaces a file, not even one that arrives during the move.
  Before renaming the note, check the same values as for a copy. If they changed or a second file now
  has the ID, keep both the file and the note name as they are and show the current choice.
  When notes use the old name of the note without a link, that name stays as an alias, and the result says so.
- Files with one ID are readable. Editing waits for the repair. World and Lookup give the selected
  file a new ID in place. Links by path still open that file. A name can match several notes.
  Name the file that keeps the ID and a waiting Log draft. The DM still has to save the line.
  While several files share the ID, the line waits. If another kind of entry keeps the ID,
  keep the draft available to copy to a World note.
- Notes in a place loop name each step:
  `North Gate is in Ashfall Keep, and Ashfall Keep is in North Gate. Change one of them.`

**The fight.** With no run open, a creature or an NPC has `Start fight` ([its place](#note-reader)). It saves `Fight with <name>` with the
party and starts its run, with as many of the creature as the number beside the button. When an encounter of that name has the same roster and no run, start that one. An NPC
without a stat block opens the run's form for a made-up creature, with the name filled in. While a run is open,
the action is `Add to fight`: one press adds one enemy and rolls initiative, and an NPC joins under its own
name. For an NPC without a stat block, it opens a form under the values for the stat block, the side and the
initiative. Open the stat block search in view with the keyboard in it. Keep the person’s name above the
search, also while the DM types. Above the default window height, show as many stat blocks as fit
beside the field. In shorter windows keep the compact list. When creatures share a name, use the same source or file as Lookup
in each choice and its spoken name, in the chosen value and in the saved link. This also applies to
`Edit fields` in World and Lookup. Escape clears a filled search.
With the search empty, Escape returns to the choice. Escape again closes the form. The DM can save
that stat block to the note there. When the run refuses, keep the form and show the
reason. An NPC in the fight has a link to its row, including in Setup. Match the note ID,
so two people can share a name and stat block. An older group or roster row with only a name and
stat block stays a named creature. If a World NPC has that name and stat block, show
`No World link` on the row. Its menu offers `Link to <name> in World` for each match with
the file clue. Only the DM makes the link. Keep the row’s words and changes. Undo takes
back the link. Remove a linked row to add that person again.
Splat keeps no draft of this form.

### The note's text

The DM edits the text of a plain note or a World note in the reader, with the [note
editor](#notes-and-templates). World, Lookup, a card and a screen tile show one text with one typing history.
Ctrl+Z in either editor steps that history. The properties and a first `# <name>` title stay out of the editor
and in the file. Package entries, copies with one ID, notes outside the campaign folder and unreadable notes are
read only.

The words save on the [autosave deadlines](#keeping-a-draft), on Ctrl+S and when the DM leaves the note. Show
`Edited` below the text while the save waits, and `Saved` only after a confirmed write. A failed save offers **Retry save**. For a file or folder
that is read only, warn before the DM types that the words stay in a local draft. When the file is gone, say
`<path> is gone from its folder. Your text waits here until it is back.` A message about a save that cannot go on
stands at the foot of the pane and does not scroll with the text, so the DM sees it from each line of a long note.

Every write to the note's file goes through `texts::Texts::write`. It saves the unsaved words first, then makes
the change on what that save wrote, so Splat never makes its own conflict. A failed save stops the change and
says why. A write goes only to a file that holds this note's ID.

When the file changes under unsaved words, write nothing and keep the editor open. Say
`<name> changed on disk. Your draft is safe until you choose.` with **Compare changes**, **Copy my draft**,
**Use disk version** and **Overwrite with my draft**. Both choices have an Undo. Overwrite keeps the file's
properties, and when the file changed again, it writes nothing and shows the new version. On a card or a screen
tile, offer **Choose in Lookup**.

**Edit in Obsidian** saves the words of that file first. When it cannot, it opens the file and says why the
draft stays. Words whose note is gone or cannot be written wait in the pane's footer with **Copy my draft** and
**Discard**, whatever note is open.

### Connections

Show connections only when the note has some. Put them in a column right after the words when the text keeps
`NOTE_MEASURE`. Four or more, or open threads, stand beside the text also when it keeps only `READER_MEASURE`.
Otherwise put them under the text. A short list also goes there when the note has a table. The heading
`Connections` folds them (`kit::FoldHeading`). Under the text it stays, closed. A column goes away and gives its
room to the text, and **Show connections** on the title line opens it.

The sections are Relationships, Linked notes, Here, Residents, Members, Open threads, Recent play and History.
Under **From other notes**, `Backlinks` holds excerpts with a link to this note and `Mentions` holds plain
names. Group them by type. Each group opens on its own, shows 24 notes and offers `Show N more`. A source shows
its first three excerpts. A note that a list above holds comes again only when it says more than its place
(`Part of Emberfall.`). A press on an excerpt opens the source at those words. **Link mention** turns a plain
name in an editable note into a link. A copy of the note, or another note with its name, shows under its path.

**History** holds the events with a date, and its dates have one column so that the names share one left edge.
**Recent play** links to the session or Log that holds each line. While the index reads a change, keep the
excerpts and say `Updating…`.

**Open threads** lists the open tasks of the session in play that link to this note. World can tick a task and
add one with **Add thread…**. A story also offers `Add to <session>`. Lookup only shows them. The suggested
link alone starts no draft. Opening or closing the suggestion keeps Undo of a discard until the DM
edits or saves a new thread for the same note and session. Name both in each discard. Name the task
and session in the result and Undo for adding or completing a thread.
Keep the DM’s words, even when they match that link. An unfinished thread
stays with its note and its session. The draft menu names both. When two sessions have the same
number and title, include their paths from the sessions folder in the menu, the thread source, the
earlier draft, its help and the discard result. Choosing a draft in play puts the keyboard in its field.
For another session, show the words, explain how to edit them, and put the keyboard
on **Copy my draft** before **Discard**. Give both buttons the thread and session in their spoken
names, including the path when titles repeat. Keep the session in play. When several files have that session’s
ID, direct the DM to the Session page to choose which file keeps its history.

Back and Forward restore the note or the list with its search and filters. To open another note after Back
clears Forward.

### Questions and checks

**Tasks and questions** lists the tasks of the World notes, `Open` or `Resolved`, with a filter for the words and the
source. It also lists each item, and each paragraph that ends with `?`, under a heading `Open questions` or
`Questions`. An item without a checkbox gets one in its note with its answer. A paragraph takes no answer: a press
opens it in its note. The name of each note heads its questions, with its summary beside it. **Answer…** stands
in one column at the right, for a task whose words end with `?` and for an item that stands under such a
heading. Another task has only its checkbox. The checkbox
`Resolve: <question>` ticks the task in its file. **Answer…** opens a field under the question. **Save answer** adds
the decision and ticks the task. Each act has an Undo. Undoing an answer restores the question and its exact
draft, including spaces. Redo saves the same answer only if the question and the restored draft still match.
When questions in one list of a note read alike, give the section if it differs and the position
within the section for repeats. Use the same words on the question, its checkbox and its answer
controls in both the list and the note. Name the answer in **Recent actions**.
For identical questions under one heading, keep each draft with its
question through a tick, a save, Undo and Redo. Undo the answers in reverse order. A press on an earlier
Undo names the change to undo first. Show the position when two answers have the same words.
If the same question appears under different headings in a note, name the section in the result,
its Undo and the reason an earlier Undo must wait. A different section has its own order.
If an action has the same name as an earlier one, number the repeat in its result and Undo.
When a newer action also fits the short instruction, give the full name of the required Undo,
including any repeat number. Keep the instruction current while the earlier Undo waits.

Every write needs the line to be as it was read. If it is not, say `This question changed in <note>. Nothing was written.`

A note shows its own questions in a closed section, **Answer questions (N)**, above its text. It shows the first
eight, with **All questions** for the rest. The list and the note share one draft per question. When a question
with a draft changes or disappears, keep the answer editable above the list. Explain why saving must
wait. Offer **Copy my draft** for the text and **Discard**. Offer **Move to another question** only
for an open question in the same note that has no draft and can take an answer. Name its section
and its position among free questions with the same words there. Keep the keyboard on the same
question when another one moves ahead of it. If none is free in a readable note, ask the DM to add or
reopen one. If the note is missing, unreadable or has copies with the same ID, ask the DM to check
the file. Return the draft to its question when one readable note has the original ID.
**Save answer**, Enter and Ctrl+S all wait for a matching question.

Undo of a discard restores the answer to its question when the place is free. If a tick or a saved answer
still closes the question, or its place is unclear, keep the words under **Unfinished answer**. Only the
DM can choose an open question for those words. Keep any newer draft in place.

**Things to check** is one list of advice, so its row says `suggestions`. It has `Dates outside events`,
`Notes to write` (names that links use and no note has), `No summary`, `Nothing points here`,
`One name on two notes` and `Said twice`. Under Notes to write, **New note…** starts the note, and
`Repair in <path>` opens the link in its source, Session notes included. A link shows its first six notes, and
**Show N more** for the rest. A note with no words yet raises no suggestion.
When a group title scrolls out of view, its title and advice replace the introduction above
the list. Follow the top row through a return or an edit. Keep the list at the same height.

### New notes and NPCs

The creation form asks for a name, a place and, for a plain note, an optional type. Each label is above its field.
It shows the folder, then the file, and the campaign's own template before the DM creates the note.
If the last read failed, show why above the form or generated NPC and say that later edits may stay
in a draft. **Try again** reads the files and keeps the form. A missing name
is a fault only after the DM typed or tried to create the note. Say a fault of the name once, above the buttons.
When a template has unreadable properties or the identity of an existing note, keep its name in view.
Show the reason in place of the destination until the template is fixed. Check it again on creation.
Suggest the place that the list keeps to first, then the place of the note that is open. A storyline and an organization
start with no place. A new place for the value Place stands in the place that holds the old one. The result says
where a note was made: `Made “<name>” in <place>.` A note without a type has no place.
For a path that is taken, offer **Open existing note**. The button names the type (`Create NPC`). Escape hides the
form, and the link `Unsaved note <name>` in the header brings it back. One form exists at a time: `Create or
discard this note to start another.` Changing or clearing the suggested Place also keeps the form.
The new note opens with the caret in its text. Undo of a note made here or named in Lookup gives
back the form in World. When another note is open, leave it open and show the returned form under
**Unsaved note**. If a form already waits, keep both it and the file until the DM frees the form.

**Generate NPC** makes a card at once with a name, look, manner and want. World, Lookup and the note editor draw
it with `kit::npc_card`. The DM edits each field or presses its **Reroll**. **Reroll all** makes a new person.
**Undo reroll** brings the previous card back with the DM's words until the next edit or roll. Show
`Will save <path>`, or the reason that blocks **Save NPC**. Use the folder that holds most of the campaign's
NPCs, or `NPCs/`. Name the roll tables that gave the words, and put each fault of a table beside **Open note**.
With no such table, say `Names from Splat’s lists.` and let the DM copy the marker line for a names table.

Only **Save NPC** and **Discard** end a card. Discard has an Undo. In every other case World shows
the link `Unsaved NPC <name>` in its header, and the card waits through a restart. World and Lookup can each hold
one. When World has its own card, name both and say which one to save or discard first.

### Files and repairs

The menu of a writable note has **Copy link**, **Open in Lookup**, `Rename…` (F2) and `Delete note` (Delete).
The last two first save the text that would save itself in a moment. Words that wait for the DM (a field, a
failed save, two versions) block them with the reason.

**Rename** asks for the name in a dialog, with the current name selected. It moves the file in its folder and
updates the title, each link that leads to the note and the cards on every canvas in one act with one Undo. A
link can stand in any note, in `Timeline.md`, in a text card of a canvas or in a session note outside the
campaign, also in a comment. The words of a link change only when they are the old name. A link in code stays, and
so does a link that also means another note. Each new link leads to the note after the move: when the new name leads
to another file from there, write the path from the root of the campaign. The result names each file that keeps the
old name and each file or folder that Splat could not read. **Rename and keep alias** also keeps the old name as an
alias. When notes use the old name without a link, the dialog says how many, and Enter keeps the alias: without it
these notes no longer show under **Connections**. No alias is necessary when another World note has the old name
too, or when only the capitals change. A refusal shows beside the field and the dialog stays open. Rename and its Undo
wait for unsaved words in each file that they write, and name that file. This includes Library drafts that
wait to reopen, unfinished scenes and changes to session details. After Discard on a missing
session note or template, its last saved text can stay on screen. It blocks no World file action.
Undo or a new edit protects the draft again. When an unfinished scene blocks
a file action, name the scene, session and file. If the scene links to the note, tell the DM to
remove the link in Scene. If the action must write the session file, tell the DM to add the scene
to the plan or clear the field. Name the action to try again. The Undo gives a file that holds the words
of the rename its exact words back, if its links then lead to the note. In each other file it takes back only the
links, and in them only the words that the rename wrote. A file that changed and had a link with the new name
before the rename keeps its links. Show each file that keeps the new name on the note that came back. Redo is a
new rename to the same name: the words and links that came since the Undo stay and follow it. When a property or a
Timeline event uses the name as plain text, name that file and move nothing.

**Delete** asks first when a file has a link to the note or its name as a value. Say how many files do, open the
first three, and offer **Copy file list** for all of them. **Delete and keep the names as text** comes last.
Check that the file and folder are writable before asking and again before deletion.
On a disk without Trash, ask about the file first. The last choice then says **Delete for good and keep
the names as text**. Each
link that leads only to this note becomes the words that it shows, in the same place, and a canvas card becomes a
text card. A link that also means another note stays. Read every file again at each press. When one of these files
cannot change or has unsaved words, name it, keep the note and write nothing. Do the same when the words in a World
field or in the place of a Timeline event would name another note. Then open the next note of the list, or the
previous one.

An Undo of a delete puts back the exact bytes of the note while the path is free and no other note has the ID. A
file with links that did not change since gets its exact words back. In a note with later words in other paragraphs
only the links come back. Show each file that Undo cannot change on the note that came back. An Undo of a new note
refuses while another note, a session or a draft uses it. If **Link a note** created the note in an
unfinished scene, Undo takes back its own link and restores the scene’s exact words. If the DM has
edited the scene and it still links to the note, Undo keeps both and says why.

A reader action belongs to its campaign and its note. Its result names both values.
`Set Place to “North Gate”. It was “Watch House”.` The faults of the note itself are not results: they stay
under the title.

**Repair.** A note that does not parse opens as source text in `Repair text`, with the line and the reason and
**Go to line N**. **Save repaired note** is blocked while the draft is still wrong. **Close note** keeps the
draft. A disk change shows both versions. To overwrite there has no Undo, so it asks first. A file that is not
text opens in no editor: name the file and its fault in the footer.

When several files claim the ID of a draft’s note, World and Lookup name the files and offer
**Check copies**. Open the existing repair choices without submitting the draft. Keep **Copy my draft**
and **Discard** available. Once a single file has the ID, its reader can resume the draft.
In Lookup, leave room for the draft and its repair choices together. At minimum height
show one search result, with the open file in view. Share extra height between the list
and the reader. The list still scrolls through all the matches that **Show all** adds.

### Roll tables in a note

A table with a dice marker has a **Roll** button and a field, `Your roll`, for the DM's own dice. The result has
a line of its own under the button from the start, so a roll moves nothing. Mark the row that matched, and offer
**Copy** and **Add to Log** beside the result. Words that are not a number stay in the field. Put a fault of the
table, or of its `per` word, under the table. The table with a wrong `per` word still rolls. **Add to roll
tables** writes a marker line above a table that has dice as its first heading.

## The encounter ledger and editor

Encounters has a list on the left and the chosen file on the right. Each pane scrolls on its own, and the
splitter keeps the width that the DM chose. When both panes do not fit beside each other, the details go below
the list. One footer below both panes holds refusals and a fault of the run folder with
`Edit run folder`. The header holds New group and New encounter. On an empty page the header has none of
them, and the first act stands in the page. The list of content issues has `Try again`.
It opens by itself when a read failed and it has three lines or fewer. Wrap the warning inside the list,
also beside Lookup. When two files claim the same entry, name both paths and give each a Show file link.

Call a saved fight a fight in controls, messages and help. Keep the names of files, folders and settings.

**The list.** Drafts come first on Ready to run and Groups. Each replaces its file’s row, says `Draft` and
shows when the file changed or went missing. Show the draft’s roster and difficulty in the row and the
details. Search the draft’s creatures and notes and show the line that matched. A saved fight keeps its own
participants. When names match, add the folder or file. Number drafts that have no file yet, as in
`New encounter · Draft 2`. Search in the list and the Add to encounter picker finds that number.
Keep it through Undo and recovery while the name stays the same and the number is free.
Resume opens the draft with its unfinished fields. The keyboard
goes to the name of a new draft that has only a name, else to the search. A narrow editor shows the part with
the search. The row in the rail, `Open draft` in the Library, a restart and an Undo of a discard that opens the
editor again do the same. A menu or a dialog that is open keeps the keyboard. Back or Escape
leaves it there. An untouched new form leaves no draft. Each draft stays local through a restart or campaign
switch. A draft does not block a different encounter, group or fight.

Find the editor by the note’s ID. A group or creature with edits in an encounter opens with that encounter.
A plan link belongs to the session that requested it, also while the DM looks at another page before the save. Leave it out if that session is no longer selected.
The editor's own Back visits the tab that holds the note and gives the list the keys, also after Save or Discard.
Forward reopens the editor. While the list
waits for that note, the previous row takes no commands. Duplicate selects
the copy’s name for typing. Enter resumes a draft. Ctrl+Enter uses the editor’s fight action. Save and
resume an existing fight or save and start a new one. `Start another fight` always starts a new one.
Before any write, check the draft for Save, the roster and run folder for a new fight, or the exact
saved file for Resume. A second file
with the same fight ID blocks Resume. The draft row gives a short reason when the key cannot
resume. Keep the full file names in the details. Use the draft’s roster even from History, a plan or a tile.
The plan and DM screen mark a draft with `Draft` and show its name, difficulty and roster. A paused
fight keeps its own state. The selected draft says why a start is blocked. Below its actions, show
the draft’s own read-aloud text and notes. Resume opens the editor for repairs.
On restart, reopen a fight only when the saved path still holds its campaign and fight ID.
Accept edits to that fight. If the file now holds another fight, name it in Encounters.
Select the original fight by ID when exactly one save matches. Let the DM resume it.
A draft of a group keeps only a
reference to its unedited encounter. If the file is missing, keep the draft until the file returns.

Fights in progress follow the drafts. They show on Ready to run, and the other two tabs show a button with
the count, even for one fight. Below them stand the rows of the tab: Ready to run, Groups or History, each
tab with its number of matches. Name the empty section when only fights in progress match a search.
Each tab keeps its chosen row and its place. A saved fight that Splat cannot
read stays under In progress with its file, and History names it once. When two encounters have the same
name, each shows its folder or file everywhere it is named.

The search finds encounters, groups and fights by name, creature, session (its number or title) and note.
Each word can be in another of these. A saved fight is found by who fought in it, also when its encounter has other creatures now. Ready to run puts a match of the name before a match of a creature, and the notes last. When the row
does not show the found words, a line below the name shows them in their place. The search opens the first tab
with a match when the open tab has none. New words choose the best match, so the pane shows it and Enter acts on
it. Clear returns to the
tab where the search began, unless the DM chose a tab in the meantime, and to the row that the DM chose last.

A click selects a row, and the row holds buttons for Start and Edit. The arrows move from file to file, past
headings and unread files. Enter resumes a paused fight, returns to the open one, edits an encounter or a group,
or shows the log of an ended fight. Ctrl+Enter starts the chosen Ready encounter, also from the search.
Shift+F10 opens the row's menu. A blocked Start says why in the row and in the details.

A Ready row shows the difficulty and XP. In a narrow list, put XP under the difficulty.
A ready encounter that a plan links says where (`Planned in Sessions 4 and 7`), and the details link each
session. While Splat cannot list the session folder, hide the plan labels, links and order. Show them
again on the first successful scan, even when no note changed.
An encounter with an unfinished fight waits: `This fight is unfinished. Resume it in In progress.`
`Keep in Ready when played` keeps an encounter in Ready beside its fight, and History offers `Keep in Ready` for
one that left.

Duplicate writes a new note with a new ID and the next free name. It takes the roster, the loot and the text,
but no saved fight, and says how many groups stayed with the original. Delete is blocked while a saved fight
needs the encounter: `Its saved fights keep it. Delete them first.` The Undo of both checks the disk first and
refuses when the file changed, when a saved fight uses the copy, or when the ID or the path is in use again.

After a delete the next row of the same group is the choice, else the one before it, else another row of the same
section. A section with no rows left has no choice, so the key never goes on to a fight in progress. Undo chooses
the row that came back. Delete on a fight in progress asks first, also when the disk has a
[Trash](#files-and-recovery).

`Rename…` (F2) asks for the name in a dialog. The file keeps its path. A link in a session note that says the old
name gets the path, and keeps the words that the DM reads. When more than one note has the old name and a plan
links it, the rename waits and says why. A plain note and an alias count too. Undo and Redo follow the same rule. A
new name in the editor does the same, but the save goes on.
`Plan in Session 8` puts a link at the end of the plan of the session in play, or of one of the two next sessions.
Two sessions with one number also show their files. The
encounters of the nearest one stand first under `This session` or `Next session`, then `Other encounters` by the
day of the last change of the file. The nearest ones stand in the order of the plan. A search has no such headings.
While an encounter is in no plan, its editor offers the same act for the nearest session beside the save row. With
unsaved words the act stays in its place and says `Save the encounter first.` A new encounter shows it before its
first save, unless it came from a plan: its first save adds it there. While its fight is in progress, only the menu
of its row has the act.

**The details.** An encounter or a group shows its actions, its roster by side with CR, HP and AC, its text and
its loot. Leave `XXL` (32 px) with a thin rule between tables that stand side by side. A row of a
paused fight and a row of a ready encounter have the same three places: Resume or Start, Edit, then the menu.
Each is a quiet icon, and the framed Resume is in the pane. A place stays empty when its act is not there.
When two saves share a fight ID, each
row says `Two files have this fight` and names its file relative to the campaign folder. For more copies,
say `Several files have this fight`. Keep the log readable. Resume, Continue and Delete wait for one file,
including Delete in the session plan. Check the files again when the DM acts. A creature opens in Lookup.
A group names each member that cannot join, and says `Cannot join` only when none can. `Groups that can join` lists the
groups of an encounter, each with the XP and the rating of the fight with it. Count every member who
can join. Only members hostile to the party add XP. Use each member’s side and let the encounter’s
rules for that side take precedence over the group’s. A fight in progress shows
`Now` first: each combatant with HP and conditions, and `Its turn` on the active one. What the encounter
was before the fight stays in the closed section `Encounter preparation`. An ended fight shows its final
state, read-only. Its log and rewards open below. `Continue fight` or its reason shows before the log, so
the DM can tell it from `Start another fight`.

**Difficulty.** Show the rating as plain words at the end of a line that exists:
`XP 1,050 · Moderate`. It has no icon and no colour, because a colour would be a verdict. The word is the
smallest budget that holds the XP, and `Above High` has none. The roster's heading adds the room before the next
word: `75 to High`. In the encounter editor the word comes first and largest, then the XP in small words. The bar
below the heading draws the three budgets in proportion and does not repeat the word of the heading. Above `High` it names all three. The hover gives the numbers: `Budget for 5 at level 3: Low 750 · Moderate 1,125 · High 2,000`.

`difficulty::Scale` is the one computation. It weighs the creatures on hostile sides against the characters on
the roster. With none there, it takes the campaign's party, and then the fallback party of Campaign → Rules and
runs. The hover says which one. When an input is missing, say so in the place of the rating and name the
creature: `XP not known: Nameless Thing and 1 more`. The heading of the roster gives the XP that is known:
`XP 400 · 1 creature has unknown XP`. Compute the rating when the draft, the sheets or the rules change, never
on an unchanged frame.

### Rosters and search

Party is one fold with its member count and levels. Count allies separately from characters so
the levels still describe the budget. Say when a character’s level is unknown.
A party row that is changed or has a fault shows while the
fold is closed. Enemies follow. When a creature on the roster has another side, the heading says
`Other participants` and counts all of them.

The fields **Read-aloud and notes** and **Group notes** in their own editors grow with the text. Use the height left
after the other controls in their column, including Fight options. Shorten the usual minimum by one line
when that fits all controls and leaves at least three lines for the note. Only when the roster
already scrolls with the shortest field, let the field grow to two thirds of the roster view
so the DM can read a passage by scrolling just the roster. Leave a blank line at the end when it fits. A longer note
scrolls inside its field.

A creature's side is one of the campaign's sides or a name that the DM types (`Other…`). A side of the DM's own
offers `All members of Night watch are hostile to the party`. The choice holds for the whole side. A typed name
matches the exact key first, then the label. A side from a group keeps its relation to the party unless the
encounter already defines it. In that case, name the encounter and show its rule beside the group's
default side and any member's changed side. Label the group's fallback `Treat Night watch as hostile by
default`. It applies only when the encounter has no rule for that side. Show the encounter's rule
even when both choices agree.
The rule, encounter name and group XP in the editor and in Groups follow the encounter's
draft. Add `(draft)` to its name when the draft waits in another editor. Without a draft, use
the saved encounter. A fight in progress keeps its own rules.
A neutral creature keeps its row and its turn but adds no XP. Beside a changed side, `Use group side`
or `Use row side` removes the change and restores the side the member or creature inherits.

**A row** shows its count, name, side and stats, then its fault or `Changed` link.
For a display name alone, the original creature name serves as the change link. Omit the usual `Enemies`
label in the encounter roster. Edit and the menu stand at the right edge. Edit shows the display name,
side and maximum HP below the row. Typing a name leaves the fields in place. `More changes` holds the other
values, starting conditions, note and loot. Its heading and the row link show the same changes and faults.
While a sheet supplies HP, hide starting HP and temp HP. Keep unfinished numbers in the draft until the DM
turns sync off. They do not block Save or Start while hidden. A player with starting HP takes nothing from
the previous fight or rest. Otherwise carry over HP and any temp HP the DM left blank. The fold opens for
a fault or unfinished text. After the DM folds it, a new problem or `Show the row` opens it again.

Drag a row, use the menu or press Alt+Up and Alt+Down to move it within its block. Party rows move
among Party rows. A group has one block. For Move, Remove, Duplicate and Change one, the result and
Undo identify the source by its count, side and group. When the table has several rows, include
the row number and table size before the action. A move also names the destination row.
`Change one` splits one creature into the next row and opens
its name. Duplicate adds the whole count and says how many it added. An unfinished count, stat or
starting value blocks both actions. Name the field in the menu. Ignore HP fields hidden by sync.
Keep a rejected count until the DM corrects it, even if Undo or a missing package leaves a single
unavailable creature. When the DM retypes a missing creature’s count, keep the starting count as
the limit through the edit so each digit can be entered. `Show the row` takes the keyboard to that field. The menu also
has Open in Lookup, `Make it yours` (a package creature) or `Edit creature` (the campaign's own), and
Remove. A character with a sheet and a World NPC each count once and have no Duplicate. If a file gives
one of them a larger count, let the DM reduce it to one. Other creatures keep their count on every side,
including Party. After Remove, adding the same character or NPC again blocks the earlier Undo.
Undo can restore a duplicate that the DM removed from a file that already had both rows.

**Add participants** has three tabs. Creatures searches by name and details, with filters and three orders: Name
(Best match while the DM searches), CR and Recent. Open CR and Type directly beside Filter. Reserve the
space for a filter count so Type stays in place when the DM chooses a CR. A result gives the size and type with its stats and says
how many are already in the chosen roster or group. Mark the first match. Arrows move the mark. Show
`Enter` in a fixed space after Add, as in loot suggestions. Show the difficulty with the requested number of creatures (`After add · XP 450 · Low`).
For a search such as `6 goblin minion`, use six in the result, the stat block, the Add menu and the XP preview.
Hover or focus on another Add button gives the same preview for that creature.

In a wide window the stat block follows the mark. Keep the roster and difficulty in view. When space runs
short, move the notes below the roster first. When the reader no longer fits, show results until the DM
presses a name in the roster or results. The stat block then takes the place of the results. `Results`
and Escape return to the search. Keep the search words and the keyboard there after Add or Enter.

Groups adds a shared group to the roster. If that would repeat an NPC, keep the whole group out
and name the person. When names match, show the same folder or file as in the
picker for groups that join a fight. `Keep as a later wave` copies it
for this encounter without changing the starting XP. Keep both actions near the group name.
Party adds one member or all. If there are no members, point to `New character…` in Party.
Words typed on Groups or Party clear when the tab
changes. The search of creatures stays. The group editor shows only the creatures.

A saved encounter or group opens with the keyboard in the search, so the first letters find a creature. A new one
opens in its name. In a window with two tabs, the roster comes first and the search waits for its tab. Enter in the
name field, also in the name of a group of the encounter, goes to the search. In the search it adds the active result. Add, Enter and a drop from
Lookup raise the count of the last row when that row holds the same creature with nothing of its own
(`Added “Wolf”. Count is now 2.`). `Add as a separate row` stands in the result's menu. Splat never joins two
existing rows. When the encounter has groups, `Adding to the roster` chooses where new rows go, and Lookup names
the same place.

**A creature that cannot join** stays in the results with its reason. It may lack maximum HP, have an
unreadable file or share its ID with other files. In the last case, offer to separate each eligible
file, with Undo and Redo. Redo checks the copies again and gives the file the same new ID.
A long list of repairs scrolls above the search results. If the only matching
name leaves the group, keep the other choices until the repair ends or the search changes.
A creature of a package that the campaign does not use offers `Choose for this campaign`.
Undo and Redo change only that package’s choice. Add stays a separate step. An NPC
joins with the stat block of its creature. When names match, show the source or the shortest file
or folder label that tells them apart. Include it in the spoken names of the link, Add and Use.
Keep it beside the name in roster and group rows, previews and the stat block title, and include it
in row controls, summaries, Stat block confirmations, Add and Replace results and Undo.
The change link speaks the same row and file as Edit before it reads the changes. Put a
repeated row’s number first beside a file. In Undo, keep the new file with the replacement’s name.
Keep the DM’s display name separate from the file label.

A roster row keeps the last known name of a creature that is gone, and offers `Replace…`. The search there
replaces one row or, by default, all rows with that creature, and keeps their names and starting values.
If the roster knows no name, use the replacement’s name. Never save a placeholder as a display name.
When a missing creature hides an unfinished field, ask for the repair first. Keep the input and
show its correction when the field returns. The count stays available throughout.
The checkbox and result name the rows that share the missing creature. A party slot shows its key and
points to Library. It never offers Replace. A creature file that Splat cannot read offers its repair in place of Edit. A row that Splat cannot read stays
above the table with its line and its file. The fight waits until the DM repairs or removes that row, and names
the rows: `Choose replacements for the 2 Cinder Wolf rows before you save or start a fight.`

**The creature form** opens in the place of the finder for `New creature…`, `Make it yours`, `Edit creature` and
`Set CR`. For a new creature or a copy, only `Save creature` writes the note and puts the creature in the row.
A closed form leaves no new file.
The row that waits for a copy says `Copy goes here`. When that row is gone, the DM chooses `Use a new row`.
If another file takes the copy’s path, offer a free file name for the next Save. Keep the same draft,
source and row through a restart. Save writes only the fields that the DM changed, and writes XP and
proficiency bonus with the CR. For a changed file, list the edited fields and compare the proposed
note with the file. Keep untouched fields from that file. **Replace file** names the destination
and saves the reviewed version immediately. **Edit my draft** returns to unfinished fields and
leaves the file alone. Undo of a new creature removes its note and the row it added, if the original
table is still open and the row is untouched.
Unfinished input counts as a change. Any other use in a draft or saved roster stops Undo.
A removed row still needs the creature while its Undo can bring it back. Restore the row or save
its removal before undoing creation. A row that now holds another creature stays.

**The layout.** Below 760 px of page width, the roster and the finder take turns under two tabs, with the rating
beside the tabs. From there up, the finder stands at the right with a width that the DM can drag. The text is
600 px wide where its column has the room: at 1200 × 800, 1920 × 1080 and 3840 × 2160. Between 1260 and 1500 px a
stat block takes a part of that room, and the text is 400 to 530 px wide. When the roster
keeps a reader's measure beside that, the text stands at its left. Else the order is roster, groups, loot,
text, Fight options, so a long roster beside a stat block at 1920 px puts the text below the window. The text starts at eight rows, or fewer in a low window, and grows with its words up to a
quarter of the window. The two columns scroll together.
The rating stays in view above them. With Lookup open, use the width left for the editor.
Below 760 px, the tabs let the DM switch between roster and finder beside Lookup.

**The finder.** `6 ghoul` finds the ghoul and adds six: `6 ×` stands at the button. While the search finds a
name that starts with that number, the number is part of the name. The `CR` menu starts with `Fits the party`,
which hides each creature that is above High when it fights the party alone. A creature with no rating stays.
It does not count how many the DM adds, and its hint says `Hides only what is too strong alone.` Of names that
match equally well, the lower challenge rating comes first, so `3 goblin` gives warriors before their boss. At the
same match, book creatures with no challenge rating come last.

**The head** holds the way back with its destination (`Encounters`, `Session` or `Events`), the name and the save
row. The state, Discard and Save come before Start or Resume. If the fight buttons do not fit beside the save
row, move them together to the next line. A press that also saves says so, as in `Save and start` and
`Save and resume`. Reserve the longest word, so nothing moves while the DM types. Only a fight in progress
blocks Start. An ended fight closes first and stays in History. While an encounter's own fight is open, Save
updates the text in that fight, and the help says that roster changes wait for the next fight.

A line in the header keeps its height. It says why Save must wait, with a button that leads to the row (`Show the row` or
`Choose replacement`). Typed words that are not finished, such as a loot description, an effect or a side name,
hold Save and come back after a restart. A pending loot description leaves the state at `Unsaved`. Encounter, group and creature have one form for an outside change: it
names the differences, offers the source text of both, and waits for the choice. A creature draft has its own
Save, and Ctrl+S saves the form with the focus.

### Groups and changes

A group is a set of creatures for a fight, prepared for any encounter or for one. The group editor has the
layout of the encounter editor, with Default side and Belongs to above its members. In the encounter editor,
each group of that encounter has a card below the roster with its name, side, members and notes. `Add here`
makes the card the place for new creatures, and its frame takes the accent. For names that repeat,
use the same numbered label in Lookup, the destination menu, the card’s control names and the reason
Save waits. For an empty card, put the action before its numbered name so both stay visible
when a long name is shortened. `Show group` (`Show` beside the name in the tabbed editor)
takes the keyboard to that card’s name without changing the destination.

The card's menu moves the group to another encounter, makes it available to any, or deletes it. Each happens on
Save. Until then a group that moves stays editable under `Moving on save`. Keep its destination
visible in `Belongs to`. Edits to the group keep Undo move. It restores only the destination.
A group whose encounter was deleted
says that no fight offers it. Encounters and the plan put such groups under `Encounter deleted`.

Delete group waits for Save, including Save and start and Overwrite. Name the group in the
pending result and Undo. Include the file for names that repeat. The comparison names the group
files that Save will delete. Move each saved group to the Trash. On a disk without Trash, ask about
each file before writing any of them. **Keep the file** cancels the save and puts that group back with
its edits. A retry needs fresh answers. Recovery cancels queued deletions in open and parked drafts
and keeps the group edits. A group removed before its first save stays removed on restart.
After Save, each deleted group has its own Undo. Restore the original file and reopen its unsaved
edits without reversing changes to the encounter or another group. Recovery and Undo put each
group back in its place among the cards, including when the editor was parked.

Say how many members can join when not all can (`2 can join · XP 100`), in the list, the editor, the plan and
the fight. Name each other member with its line and its cause. The readable members can still join. `Keep as a later wave`
needs a group with no fault.

**Edit** opens a form below its row, with the keyboard in Display name. `Done` or Escape closes it and keeps
unfinished words in the draft. Each number offers Same, Set to or Add, with the printed value beside Same and
the result below the stepper. Set to and Add select the number for typing. Set to fixes the value even
if it matches the printed one. The preview says `Fixed at 21` in that case. An impossible result names the
limit in the same place. Expand `More changes` for conditions and effects, the note and the loot.
A roster also has side, initiative group and starting HP. D&D Beyond
decides the HP of a player while the encounter syncs. The form says so.

A clean encounter or group follows changes to its file in place. Copy gives the original draft followed by
unfinished words with their field names and row numbers. Such a copy starts with a line that says it is recovery
text, so that nothing reads it as a note. These extra lines stay out of the source comparison and the file.
Under the summary, name the parts that Overwrite takes from the draft. An unfinished field on a row counts as an
edit to the roster or group members. Overwrite keeps those rows with their words and the other parts from the
file.
If Splat cannot separate Loot from notes safely, keep both versions and explain why.
If an encounter, group or creature has unfinished fields or cannot be written as a note, explain why in
place of the comparison. `Copy my draft` copies the labelled fields and the DM’s notes or Markdown.
`Edit my draft` returns to the form. Saving after a correction checks the file again.
Use the same checks for comparison and Save. Taking the disk version and undoing that choice affect only
the named note. Keep the other forms and the files they started from.
Check the file again on each attempt. Show a newer version for a fresh choice or name the file and the
reason for a failure. After saving, show what the file holds.

Each row, group and file owns its last result with its Undo. An edit of the row ends it. A later act on
the same object takes its place on screen, and Ctrl+Z still takes back both, one press each.
Undo and Redo check the affected rows together. A move keeps the current values. A removed row
returns with its key, position and unfinished fields. Back keeps these steps even when the draft
matches the file. A clean editor with history alone stays out of the draft list. A hidden step
names the draft on the first press and changes only that draft on the second.

Save ends the editor’s row results. A reader’s Add can still be undone while the saved encounter
stays open and the row still matches. An edit or a reload that changes the row ends the result.
A reader shows the action only while its own Undo button is visible. Keep a notice about cleared rolls through file comparisons and saves until the DM
dismisses it or leaves the editor. Undo of a discard brings the draft back with its row results.

### Loot lists

One editor holds both `Encounter loot` and, in `More changes`, `Loot for Ember Cultist`. Name the owner at
the field, in the picker and in the result. When a name repeats in the roster or a group, include the row
number in that name and on Edit, as in `Cinder Wolf (row 6)`. When a row has several creatures, say
`each of 3` so the DM knows that each carries the loot. Each line starts with a count of items or rolls.
The field and any rejected count follow their line when another line moves or goes away.
When the file replaces a reward in place, show its new count. Keep the keyboard in the
description if the DM was editing it. Ordinary words edit in place. An item name opens its entry
in Lookup, and an explicit link keeps its own target.
A quantity above one is part of the words (`2× A pearl`).
Undo and Redo of an addition, removal or replacement check only that owner’s list, including unfinished
descriptions. They restore the exact links and quantities and keep other owners’ changes.

The field below the lines takes a description. While the DM types it suggests roll tables, then items. Down
chooses a suggestion, and Enter without a choice adds the words as they are. `Enter` stands on the button that
the key presses: `Add as text`, or `Add` of the chosen row. The first Escape closes the suggestions and keeps the
words. The next one leaves the editor. A letter or Down opens the suggestions again. The field stays in the roster.
Its hint explains where to edit a creature’s loot. The suggestions end with `Roll on a table…` for the
campaign’s marked roll tables and `All items…` for a scrolling list with quantity and rarity. Both open in
the place of the finder and of the stat block beside it (`EdgeColumn::spans`) for encounter loot when
there is room, so the roster does not move. In a creature row or a single column, keep the picker with
its owner. Give the full item list half the roster height, with room for at least six choices. Keep
quick suggestions to six items.
In `All items…`, show a single selected rarity by name and several by count. When no item matches
with the filter on, offer `Clear rarity` beside the result. Keep the search and quantity.
In item suggestions, show the source once in the detail line. Drop whole facts before cutting the file. For items with the same name from one
source, show the shortest folder or file that tells them apart. When several folders are needed,
show them before the facts. Keep the words that differ in each folder and any file name in view.
Leave room for the added item’s name. Keep that detail in the names read
aloud, the added line and the results of adding and removing it. Keep Add beside the name and detail. Leave the other choices visible when the full file appears on hover.
`Participants` brings both back.

The list of tables starts with the keyboard in its search. Search and suggestions match the key or
the visible name (the last heading above the table, or the file name). A row gives that name and the dice.
Tables with the same name in the campaign also show the file and key, even on separate pages or
after a search. Each hint gives the file and key. A table shows its file, dice and possible results.
`Roll now` draws results that the DM can reroll one at a time. Put each reroll die between its roll
number and result. `Add to loot` takes the results, and `Save rolls for play` keeps the roll itself
as a line. A saved roll offers another table and a roll now, which replaces only that line. If the line
goes away or changes, keep the results for review and offer `Add to loot`, even when another line
has the same words. A lower count hides results and draws none again when it goes back up.
When the DM cannot add the visible results, give the reason beside the button. Update it on every
reroll and count change. A result that is empty or names another roll has to be added by hand.
A missing or faulty table says why it cannot roll.

The draft keeps typed words, a quantity and rolled results for their own encounter. A roll holds neither Back
nor Save. When Splat reloads a changed file, it clears that file’s pending rolls and says so.

A creature's list is one cell of a table, so it refuses `;`. A Loot section that holds more than a list belongs
to the text, and the editor says so.

## The live run

A run has three phases: Setup, the fight and the results. Each has the list on the left and one panel on the
right (`src/gui/pages/run/`). On a wide window a third column shows the recent log, in Body when the
column has its full width. The page is never wider than
two large rosters and the widest panel (2,080 px), so AC, PP and HP stay near the name on a 4K screen.

The way out has the name of the page where the fight began (`View encounters`, `View session`,
`View DM screen`) and keeps the fight open. It is in the `Fight` menu in each phase. The fight's name has its
session beside it (`Bridge Ambush · Session 12`, `header::fight_name`), in the second row of the header.
While the fight runs, show where new notes go, even when the fight began in an earlier session.
Ordinary saving is silent.

### Roster and setup

Below 560 px of roster width, use `Small` for the summaries of carried HP and unapplied amounts
under the rows. Keep all names and values, and keep the usual size for errors and actions.

**Rows of a fight.** Keep initiative, side and portrait, name, AC, PP (passive Perception), HP and states in
aligned columns, with one height and one set of columns for the whole roster (`roster::Plan`). Unknown values
are `—`. Hide the PP column when no value is known, or when most are unknown on a narrow roster. While an attack
is armed the column says `HIT` and gives the chance to hit.

- A list with room for each row in two lines has larger type and the states under the name (`ROOMY`): the large
  type from 640 px wide with 72 px for each row, and the regular type from 520 px wide with 60 px. A 1920 × 1080
  window shows 12 rows in the large type and 15 in the regular one. The turn heading grows with the rows.
- The size fits the most rows that the fight had (`RunPage::most_rows`). When a creature leaves, the rows keep
  their size, so the list never jumps in both directions.
- With connected sheets, leave room for a sheet update and a sync alert beside a refusal before choosing
  the row height. Keep the rows still as messages appear and clear. Two-line rows can give up 4 px of padding.
- In a list with more rows, from 760 px the roster uses the regular type and a separate states column. Below
  that it uses the compact type. When the rows do not fit at 52 px, a roster from 560 px wide or with ten rows or more keeps the states
  beside HP and lets the rows shrink to 28 px (32 px from 760 px wide). Else the states go below the name.
- The name takes at most 432 px. Keep a copy number or short note when a name is cut. In a narrow roster,
  keep names up to 120 px whole before giving conditions more room. Longer names use the width left.
- **What gives way in a narrow row**, from the first to the last: the words of the note and
  the facts at the end, the conditions after the first (they go into the count), the result of a roll, the mark of the
  note, the first condition, the end of the name, what waits for the DM, and the HP with its change. `Plan::new` gives the HP, what waits and the name their room, and
  `States::fitted` does the rest. What waits in one row takes only its own width from the names. The other
  states take the room that the HP of their row leaves, and give way to a change of that HP. A row with states that
  do not show always has their count, except beside what waits (a save, `No initiative` or both) in the one step in which its HP change shows. Where wide HP leaves too
  little room for the count, the names give it the missing part. The menu of the row has what waits. The hint has what went. An action that recharges shows
  `spent` alone when the name of its action has no room.
- The HP column has room for the largest change that a creature can get. In one line, a change that is wider takes
  its room from the states of its own row, so that change moves no column. A hit that takes the last temporary HP can give
  the names more room.
- States below a name stand close under it. Their links start under the middle of the row, because a click on
  the middle chooses the creature. A name keeps its line with no state too, so a state that comes moves nothing.
- Each row of a running fight keeps the room of its menu button, so the button covers no number and no link. When
  the names need that room in a list of two lines, the button stands at the end of the second line.
- A row shows a hint only when it cuts something: the whole name, all the states, or both. Else a hint would cover
  the next targets. What a click does stands beside the armed action and on `Damage`.
- `State::listed` gives the rows in the order on screen, and the keyboard goes through the same list: in Setup
  the order of the file, then the order of the turns.
- A row that takes no turns is dimmed and goes to the end of the list: an absent row, and a monster at 0 HP
  (`State::sits_out`). It keeps its place in the order, so its turns come back there. A creature of the party
  at 0 HP keeps its place and its colours until its third failed death save, and its row counts the death saves (`2 failed 1 saved`, each with its
  mark; a narrow row keeps the marks and the numbers). The result of a death save or its reroll
  reads `Rolled 1` to distinguish the die from those counts.
- A star, a blue fill and a bar at the edge mark the current turn, and a chevron the next one. The selection has
  its own mark and fill, and its name keeps its colour: a name in blue has the turn, in the row and in the title
  of the panel. The row that the keyboard is on has a ring when it is not the selected row.
- `State::turn_after` says who is next, for the chevron, for `Next: …` and for `Next turn`. A creature that
  waits to move to a lower total can be next again. That is a new turn: targets, shares and Amount clear.
- Show current and maximum HP above a thin bar, with temporary HP as `+5 temp` and its own part
  of the bar. In a narrow row the word `temp` goes first, then the last change. In the panel the name comes before the change. HP is bold on the current row and
  when it is damaged. Every number and word beside it stands on its baseline (`hp::beside`), because
  GPUI lines up the boxes of two sizes and not their letters. Put the Bloodied mark beside the maximum HP
  of every present creature at half HP or less and above zero. Keep the word in the accessible name.
  The card uses the same display (`roster::life`).
- Every row keeps its side mark and portrait. The right end of a row has its menu button, as in a list
  (`IconButton::on_row_hover`): on the selected row, and on another row under the pointer. The actor of an armed
  action shows the action's icon there, and each of several targets shows `½`, filled when the target takes half.
- When the roster does not fit it scrolls apart from the card. Build only the rows near the view. Each turn
  scrolls the current and the next row into view. When a change of width gives the rows another height,
  keep the top row and the visible selection in view where space permits. Closing Lookup restores the
  same place unless the DM scrolled, chose a row or advanced the turn.

**States** (`roster::States`). First come the other HP words and what waits for the DM: a missing initiative, a conflict or sheet read error,
a due save and a number. The two answers of an open save have their question: `Save? Failed · Saved`. Then death saves and concentration, the effects, and the plain conditions. When space is
short, the HP word goes first, because the number says it, and so does `Concentrating` beside a due save. The DM's
note comes after the conditions and their count, with its icon and as many of its words as have room, else
its icon alone. The first states, one condition and the count keep their room before that icon. Without it, the note is
in the hint of the row and in its menu. The other words become short (`Conc.`, `DC 12`, `Apply 8`).
Before counting hidden states, try short rule names (`Rstr. · Poisoned`, `Conc. · Exh 3`) if they let
every state fit. Shorten the fewest names by taking the largest savings first. Keep the full names in the hint, accessible text and rule links. The name of the
first condition can be cut to a few letters, and the level of Exhaustion always stays. No other icon stands without
its word or its number: what does not fit counts in `2 more` (`+2` in a narrow room). What waits for the DM has its
room before the other states. Beside a pending save, keep the failed death save count even if
the successful count has to move to the hint. When there is no room for the result of a roll too,
the hint has it. Beside a pending concentration save, name the ability of a completed save
when it fits without losing another control or count.
Last come the facts: a side of its own, `as <creature>` for an NPC with a stat block, changes, loot and the
other sync states. They have their room before the words of the note. The accessible name holds every word. While an action
takes targets, the conditions, the note, the count and the facts of a possible target are a part of it, so a click on
them chooses the row. Else each part has its own press:

| Part | Press |
| --- | --- |
| A condition with a rule | Shows the rule as a card at the row (`link_card::pin`). The keyboard stays, and the next key or a press outside ends the card. A long rule scrolls, also by Page Up and Page Down. A press on the card reaches no row under it. `Read Prone` in the row's menu opens it in Lookup |
| The note, `Grappled by the chain` | Opens the note in Edit |
| Another effect, `2 more`, a count of rounds | Opens Conditions. A count that hides something that waits opens the row's menu |
| `time is up` | Removes the effect |
| A count of uses | Spends one; at 0 opens the row's menu |
| A recharge | Marks it spent. A spent one that rolls at a turn opens the row's menu, and another one rolls |
| `Failed · Saved` after `Save?` | Records the open save of a target |
| `Save failed`, `Saved · 3 damage (half)` | Asks for that ruling again: `Save? Failed · Saved` comes back |
| `Save DC 12` | Rolls the concentration save, or opens the row's menu when there is no bonus |
| `Apply 8 damage` | Applies the number that the DM left on the row |
| `Save needed: 9 damage` | Opens the row's menu for the ruling: `Full`, `Half` or `Drop` |
| `No initiative` | Opens the total |
| `Conflict` | Opens the conflict on the card |
| `Sync error` or `Error` | Opens that participant’s sheet error in Edit, also from the row menu |

A press on a part acts on its own row and changes no target and no amount. One that opens Conditions or Edit
selects its row. A roll's result goes under the states when the row is 52 px or taller, else beside them.

**Row menu.** The button, a right-click and Shift+F10 open one menu. The key first brings the row into view. The
menu starts with what the armed action, a question, a reroll, a defence, a due save, a number not applied or a
counter offers for this row, each under a heading. Then `Conditions`, `Edit`, `Short note`, `Note`, concentration, the row's
turns, `Read <condition>` and `Remove from fight`. A right-click leaves the keyboard row in place.
Only its menu button names Shift+F10. The open menu takes the keys, so its items omit page shortcuts.

- **The row's turns** (`Run::turns_action`, Alt+A). `Mark absent` or `Mark present`. For a monster at 0 HP,
  `Keep its turns` or `Skip its turns`. The campaign's rule makes the first choice when the monster dies, in the
  same step as the damage. When the row that has the turn becomes absent, the turn goes on in the same step.
- **Remove from fight** (Delete on a row of the list, in Setup and in the fight, and never in a field). The row goes
  with its effects, and Undo brings all of it back. The Log keeps its lines, and an effect that it gave to another row
  stays. Refuse it only for a thing that would be lost: a number, words or a sheet change that waits for the row
  (`Run::still_waits`). The reason names the thing and what ends it: `Apply or clear 7 damage for Wolf 3 first.` The
  fight also keeps the last row that can take a turn, whoever has the turn. A row that left acts nowhere
  (`Run::row_of`), and its own timers stand still. In Setup a number stops nothing, because no row shows it: it goes
  and comes with its creature. Only the row that left stops being a target, also when the turn leaves with it. A
  number in Amount stays with the targets that are left. An armed action ends with its actor or its last target. The
  Delete key goes on to the next row on screen, so the same key takes the next one out. After the menu in the fight,
  the keyboard goes where the panel is, and the ring stays on the row that it marked, or goes to the panel when that
  row leaves. When the chosen row leaves and no target is left, the creature that has the
  turn is chosen, and in Setup the keyboard's row. A hero who comes back without HP (`Add to fight`) comes back
  absent, so that `Edit` has a row.

**Setup.** Each row has the name, `+1` and `Roll` for an NPC, `Roll` for a player with no number, the initiative
field, the two arrows for a tie, the place, `Here` and the menu on one line. **+1** adds one more creature of this
kind to the same side, with the changes of the row.
The second line gives the short note, side, HP, AC, PP and states, and `Shared roll`
when several present rows have one roll. Keep every slot when it is empty, so no field moves.

- Enter in a field saves the total and goes to the next missing one. `Roll NPCs` (Ctrl+R) uses the campaign's
  default, and the button beside it rolls another way for this roll only. Rows that share a roll share one
  total.
- Show the places only when every present row has a total. The arrows change the order of rows with one total,
  unless the campaign keeps the roster's order for ties. A tied row keeps both arrows, and the one that leads out
  of the tie is blocked. After a move the keyboard goes to `Start round 1`, except on an arrow that was pressed by
  key and can go on. The ready line names who goes first and each tie of different rolls
  (`Same total: Guard 1 before Guard 3`), and its hint lists the whole turn order.
- The row menu has `Edit`, `Heal`, `Short note`, `NPC`, the three roll modes and `Remove from fight`. For an NPC,
  `For every Cinder Wolf` chooses `Roll initiative` or `Initiative score (11)`, and `Average HP (33)` or
  `Rolled HP (4d8 + 4)`, as one step for all rows of that stat block.
  Show a value or a check only when it applies to every target. Each row uses its own bonus for a score
  and its own dice for HP. A shared roll uses the first row’s bonus. Undo and Redo name the row for one
  target or give the count and stat block for several (`2 × Guard`).
- `Heal` opens Edit with the keyboard in the field. It is for a heal before combat, up to the maximum, as one
  step (`Run::heal_in_setup`).
- `Start round 1` and the ready line use one check (`Run::setup_blocked`). An unread roster line blocks the
  start with `Fix the unread row first.` and shows its file above the list.
- Setup shows the session for new notes and events, or `No session`, beside the title or on the ready line.
  Show the relative file for namesakes. Keep the travel day and time beside the session even when
  the name or file is cut. Give the destination less than half the line so the fight name
  or initiative message stays in view. Cut a long list of missing rolls in the middle so the
  first participant and the reason stay visible. Leave one word space after the ellipsis
  before the day or the reason.
  Hover and speech give the full name and, when names match, the path from the session folder.
  A session chosen on the DM screen or from a plan stays with setup through a restart.
  Preview HP for that session. A different session on another page
  cannot change the hidden setup’s preview.
  Opening setup from Encounters or a plan that matches the default leaves play alone. **Start round 1**
  checks the destination again, even after a restart. Starting HP uses the rests of the chosen session.
- When party HP carries over, the message and Log name the source of each changed value. Name the
  source once when it is the same for all. The message gives the previous values and offers
  `Use the starting HP` or `Use the saved HP`. It acts on each row that still has the carried HP.

### Header and selected participant

The three phases have one header of two rows (`header::live`, `header::at_rest`), so that Undo, `Add to fight`,
the `Fight` menu and the tabs have one place from Setup to the results. Nothing in the fight changes the height of
the rows or their places. In a list below 640 px the phase has one more line, over the tools.

1. In Setup and in the results: the phase in the size of a title (`Setup: Bridge Ambush`, below 560 px only the name;
   `Ended · Round 3`), the acts
   of the phase at the right, and one line under the title. In Setup these are `Roll NPCs`, `Start round 1` and the
   ready line. In the results they are `Continue fight`, `Close fight`, and the outcome with the XP. In the fight:
   whose turn it is and who is next, in the two largest sizes of the page, then the round and `Next turn`. Below
   560 px who is next stands under the turn in Body. Keep the height of both lines even for short names.
   `Next turn` shows `Ctrl+Enter` from 640 px of roster width. Changes to the names, round or reminders
   never move the button. Fit the heading in the remaining space, first at a smaller size, then cut both names.
2. Undo and Redo, one place for what the DM must hear now (the turn's reminders and the last D&D Beyond roll, else
   the fight's name when it has room), `Add to fight`, the `Fight` menu and the `Log` and `Prep` tabs. The last roll
   always shows, in a small place its total only, because the DM waits for it. The reminders get the room beside it.
   After the first roll `Add to fight` is its icon in a line
   that is not wide, and the next roll moves nothing. `Alt+R` opens the list of the rolls.
   Reminders that do not fit show the start of the first one and how many
   more there are, `Lair action at 20 +2`, and only the number in the narrowest place; a press opens the list. The menu has the acts on the whole fight: the way
   out, the party sync with `Connect D&D Beyond`, `Pause fight` (`Close fight` in Setup) and `End fight…`. Below 560 px it has `Log` and
   `Prep` too. After the end `Add to fight` is blocked.

What waits for the DM stands in the messages below the roster (`header::alerts`): why no turn comes
(`State::no_turns`), `All enemies are at 0 HP.` with `End fight…` (`Run::enemies_are_down`), `Recording silence`, and the first sync conflict or error with a link that opens it. When no
row can take a turn, `Next turn` is blocked. The run strip shows that reason in the place of `Next: …`
(`Run::next_words`). The heading keeps the name of a creature that died on its own turn. With no current turn it
shows the reason itself. Suggest `Keep its turns` only when a row offers it. If only fallen party members
are present, suggest checking death saves or restoring HP.

**Undo and Redo.** `Undo` names its step, `Undo: 5 damage to Guard 2`, with the whole words on hover. In the
fight it keeps one place, so that it does not move under the pointer. After the fixed tools,
Undo takes just under half the remaining space, between 194 and 300 px. Measure with the usual
`Add to fight` button so that Redo stays in place when a roll arrives. When words do not fit, keep the act, the start of the name and any
number or letter that tells two creatures apart. Let the Undo icon stand for the word to
make room for the act and name, as in `add Restrained, Cind… 8`. Cut the act only when it cannot
fit, never inside a number. Redo is an icon, and its hint names the step. Ctrl+Z works in the
fight, also from Amount until the DM types there. Then it edits the field. Ctrl+Shift+Z is Redo. A step for
several rows counts them (`10 damage for 3 participants`). When damage, healing or temporary HP differs
by row, omit the amount (`damage for 2 participants`). A step with different acts says `2 changes` when its
words do not fit. The steps last until the run closes, at most 100.

- While an action waits for its targets, Undo takes back what the DM did for it, newest first: each target that
  came or went (`Undo: target Cinder Wolf 2`), each ruling on a save (`Undo: ruling on Cinder Wolf 2`), then the
  action itself, as Stop does (`Undo: choose Fireball`). This writes nothing, and it has no Redo. The next Undo takes
  back a step of the fight. All of this is one list (`Dock::chosen`), and an act on the targets goes through
  `Run::choose_targets`. A step of the fight takes the list with it, and its Undo gives the list back. When that Undo
  brings back an action, the entries for the present action go. `Resume` gives the list back too. A key that leaves
  the targets ends the entries for them. The roll of the damage or an outside change of the fight file ends the
  entries from before it. A creature that leaves ends only the entries that name it,
  and each entry of targets made after it became a target.
- Undo writes the file first, and only while the file holds the bytes that the run wrote or read. Else nothing
  changes and the footer says why, with the file's choices. If the fight has the keyboard, pressing
  Undo or Redo again after a refused write names the button that can retry the step.
- Each step holds only what its act changed (`src/encounter_run/step.rs`). A value that something else changed
  later stays.
- No creature leaves the fight with unsent words. While its note or its effect field holds some, Remove, Undo of its
  arrival and Redo of its removal refuse, and the reason names the creature (`Run::still_waits`). While
  the reason is true, the message has a button that opens the place, such as `Show the note` (`Fix::Show`).
- With nothing to undo, `Undo` keeps its place and has no frame.
- A new step or roll ends Redo. Undo of an ending has no Redo. The header gives shortcuts only for
  steps the fight keys can take.
- A change on a linked sheet ends only the steps that touched that row. The notice says so:
  `Undo no longer takes back 2 earlier steps.` The Log names them.

**The Log** goes by round and turn (`src/gui/pages/run/log.rs`). The newest turn is first, and its lines stand in
the order in which they happened. What the start of a turn does (a reminder, a refill, a recharge) stands in that
turn. A turn with no lines shows only while it is the newest. After Setup, one line says
`Initiative set for 20 participants.`: the roster has the totals, and `Copy log` has each line. Each line says who did what to whom: `Cinder Wolf 1, Bite → Iselle Marrowind: 19 vs AC 13 (1d20 + 4: [15]).`, then
`13 damage to Iselle Marrowind (Cinder Wolf 1, Bite); 14 HP left.` An attack line gives no verdict, because the DM
can rule after it. The dice of a damage roll are muted. `Copy log` copies the text oldest first.

**Messages.** The run has one message footer below the roster, in every phase (`Run::notes`). It holds the
changed file, a failed save, a refusal, the numbers that are not applied, a sheet's change with `Log`, and
Setup's HP messages. One `Dismiss` ends all that can be dismissed. A refusal and the file fault behind it are
one message.

**The card** pins the selected participant's name, HP and `Edit` at the top, then Amount, then
Conditions, Concentrate and Effect, then the place of the action with its verdict. A rule parts these from the
creature that acts. Under the rule stands one line with its AC, saves and speed, then its sheet or stat block,
which scrolls. A stat block opens at its actions the first time in a fight, and later where the DM left it.

Each number stands under the name of its own creature (`Run::card_apart`). While an action has another target,
the top is about the target (an attack adds its AC: `AC 13 · Bite by Cinder Wolf 1`), and the name of the actor comes first
in the line over its stat block. Beside Lookup the actor's name comes before its actions, and the first
action keeps its button in the narrowest head. The help on how to use
an action shows until the first one of the fight. The place of the action keeps its room, so that a click on an
action or a target moves nothing.

The head has one height for every creature, so the next turn moves no control. Its second line
(`dock::head_line`) says who acts on the creature or names the targets. Else it has the death saves of a hero who
is down, else its concentration, conditions and effects in words and then the DM's note, else the side and the kind.
A row that is too narrow only counts the conditions. This line has as many of them in whole words as have room,
then `+2`, and the hint has them all. While it names targets, the death saves stand under
their own heading (`Death saves: Iselle Marrowind`). A press on the note opens its field, and the hint has the
whole note. The tabs of a hero's sheet come before the portrait and the sync state.

**Notes.** Edit has both under `Notes`. The short note stands after the name everywhere (`Guard 1 · Red base`).
The note is a list of lines that the DM adds to.

**One subject.** Amount, Conditions, Edit and Effect are always about the creature that the panel names. With
several targets the title counts them (`4 targets`), and a condition or an effect goes to each of them as one
step, as the damage does (`Run::subjects`). A condition that only some have says `2 of 4 targets`, and a press
gives it to the others. A target that has it keeps it, with its time. The condition grids in a fight, an
encounter or group, and Party show the level beside Exhaustion. Screen readers use the whole button
or checkbox label, including the level. In a fight, type the condition name to find it. Give the
button a level when all targets have it and agree. When only some have it, put their common level
with the count instead. Undo and Redo name the level removed when all agree.
For different levels they say `remove Exhaustion`, and the log keeps each creature’s own level.
A press adds level 1 to those who have none. With several targets, the Effect hint and the accessible
names of the button and both fields include the count (`Effect on 2 targets`). Concentrate waits for one
creature, also by Alt+C. Only a single creature can show `Concentrating` on the button.
Edit opens for one, and stays open under its name when a second target comes (`Edit Ember Cultist`).
A key or a menu that opens one of them for another row selects that row (`Run::bring`). An action that waits
for its saves is put aside then, with `Resume <action>`.

**A number is never lost.** A number is one object (`dock::Number`) from its first digit or its roll until the
DM applies or drops it. It belongs to the targets beside it. When the DM goes on (another row, the next turn,
another action or roll, Undo, Escape, `Stop attack`, `Pause fight`, `End fight…`), it stays on its rows
(`Run::leave_amount`). The row shows `Apply 8 damage`, and the footer says
`Not applied: 8 damage for Ember Cultist.` with `Apply` and `Drop amount…`. With several waiting, the
footer says `Drop all 4 amounts…`. The row menu shows `Drop 6 damage…` with the target's name.
The accessible name says that the DM must confirm.
Dropping has no Undo. A dialog lists every affected share, target, open save and amount without a
target, including those behind a count in the footer. `Cancel` has the keyboard. Confirming drops
only the reviewed shares. The number in Amount stays.

- If Splat cannot read an entry, its row says `Check “5-”`. The row menu lets the DM correct
  that entry in Amount or drop it after confirmation. Apply on the row and in the footer skips
  incomplete entries. When the same words wait more than once on one row, number them oldest
  first and name the source when known in both menu choices and the Drop dialog.
  The footer lists incomplete entries separately from the ready amounts.
  Correct resumes an action put aside with all its targets and rulings. After Stop or recovery,
  the action is gone. Enter or Review puts the corrected damage on the row for a fresh ruling.
  An informational message links to that row’s save until the DM settles it, dismisses the message,
  tries to apply all amounts or takes another fight step.
- An attack or a save has one number, and the number names it. A digit, a defence, a new roll or a ruling changes
  how much it is and adds no second one. A number that the DM types while the action's own waits on its row is a
  number of its own, and it adds a second hit. The next turn waits for none of them.
- `Run::numbers` is the only owner. `Resume` puts the number back in Amount when each share still waits as it left.
  When the DM settled a part, the action is over and the rest stays on its rows.
- Enter, the row, its menu and the footer apply a number through one function (`Run::spend`). It ends the attack or
  the save that the number names, and starts its spell if no step that stands cast it. Undo of a hit from Amount restores
  the words, targets and shares, and the action that they ended. Undo of `Apply` on a waiting number puts it back
  on its row. After Redo that number waits nowhere, also when the DM changed it.
- Undo of a number from Amount ends the matter. The number is there to change or to apply again: healing comes back
  as `+5`, so that Enter heals. Temporary HP has no sign, so its number does not come back. When the DM goes
  on and did not change the number, its targets or its shares, it does not wait (`Run::returned`). The same is
  true for the number of a save that is put aside, when the DM goes on without `Resume` (`Cast::returned`). The
  Log keeps its roll.
- A number that has no target goes to no row. The footer names it first,
  `Not applied: 9 damage with no target.`, and `Put 9 damage in Amount` gives it to the creature that the panel
  names.
- A number whose target still needs a save waits for the ruling, also after `Stop action`. The row says
  `Save needed: 9 damage`, and `Apply` in the footer refuses until the DM decides in the row's menu.
  Give each waiting save its caster and action in the menu heading, the accessible choices and the
  Drop dialog. Number several saves on the same target in the order of the actions, oldest first.
  The refusal offers `Review Brannoch Vale’s save` to open that menu. A Review link focuses Full for that
  save, even if a separate amount waits above it. The footer lists ready amounts
  separately so the DM can still apply each one on its row.
- A local draft keeps each target’s share during entry and correction, even before the DM leaves Amount.
  Recovery puts the shares on their rows without applying them. A number returned by Undo and left unchanged
  stays out of the draft, including while its action is set aside. A roll with no target ends with its action,
  and the Log keeps it.

**Letters and digits.** The DM looks at the table. A digit or a sign goes to Amount from every place of the
fight that takes no words: the roster, a button, Conditions, an empty Effect field, and Lookup or Notes outside
their fields. A letter alone opens a part of the page, changes the number in Amount or rules on the attack (`I`,
`M`). It never deals damage and never moves the turn, so the turn has Ctrl+Enter, and Alt+letter changes a row.
In Lookup, Trackers and Notes beside the fight, Ctrl+Enter goes to the next turn too, and the keyboard stays in
the panel. With the caret in a link, or with a picker of the note open, the key is the note's. After the DM picks
a link, the caret is behind it and the key goes to the next turn. A list keeps Ctrl+Enter for its alternate act
only on a page with no fight. While the Notes panel has a note, a letter in the roster or on a button starts a
word in the note. A number or a sign that the DM began there goes with it, also out of Amount (`3 wolves`, `- a
cave`; `Run::amount_is_words`). When the DM takes that number back (Backspace), the keyboard stays in Amount, and
a letter still starts a word in the note. This ends when the DM presses into Amount, goes to a target, applies
an amount or ends the turn: then a letter in Amount is a key of the fight. While Notes has no note, the letters
for it do nothing: they are the DM's words. After a number that began in Amount, and with Alt, a letter is a key
of the fight beside Notes too. Beside Notes, Escape in Amount always goes to the roster, also when it ends a
number, an action or a look at another creature first.
The list of conditions keeps its letters. In an open find bar, Ctrl+Enter is the key of the bar. Amount takes no letter.

**The keyboard after an act.** Beside a panel, an act leaves the keyboard at the place that the DM used last:
Amount, the panel or the roster. A button or a menu only borrows it. If the DM is writing outside the fight,
choosing a combat roll gives the fight the keyboard. A text field of the fight keeps it, and so does
the list of conditions by key. A new turn shows another creature, so it ends such a place, and the keyboard
goes back to the last one. An act from a dialog or from the strip on another page asks for no place in the fight
while a panel is open there. With no panel beside the fight, the keyboard goes to Amount after an amount and after
a turn, also from the strip. `KeyboardAt` names each place. `note_keyboard` reads it at each key and at each press
and release of the pointer outside a menu and a dialog, before the act, because a frame shows only where the
keyboard was. `RunPage::end_act` is the one end of an act.

**Shortcuts on controls.** The dock and roster name a shortcut only when it does the same thing
on the same row as a press (`RunKey::resolve`). A key that gives a refusal has no shortcut label.
H answers an open save before it can change any share. Show the attack, Conditions, Effect and
repeat keys when the fight has them, even beside Lookup. A field in Lookup or Notes keeps its
letters. So does the Conditions grid. Beside Notes, the hints name `F` and `H` only while a letter
is a key (`Run::letters_are_keys`).

- Amount: Enter deals damage, Shift+Enter heals and Alt+T gives temporary HP. `+5` heals, `−7` deals damage, `=20`
  sets HP and `3+4` adds. A button that says another verb than the sign refuses. Refused words stay in the
  field, with the reason.
- Ctrl+click or Space adds a target to the same amount. Beside Notes, Space after a number that began outside
  Amount is for the note, until Ctrl+Up, Ctrl+Down, Ctrl+click or a press into Amount (`Run::amount_is_words`).
  A digit goes on after the amount that the DM types, also after a new target, a visit to another page or a look
  at Lookup. Closing the last side panel returns to the same field in the same fight. Keep the caret and
  selection when Amount moves above the panel and back. Backspace edits the number and a digit replaces
  the selection. A new target has its own field. Keep a deliberate move to another control.
  A digit takes the place of a rolled number, and of one that came back to Amount: after Undo, `Resume`,
  `Put 9 damage in Amount` or a new ruling. That number is selected. Escape empties the field (`Run::amount_goes_on`). The number comes back without the button that
  applied it: after healing or temporary HP, Enter deals it as damage. `H` halves the share of the keyboard's
  row, and the help names that row. For one plain target it is refused with the reason
  (`Run::half_refused`). Say what Enter does for several targets, for a half share and for `=`.
- `E` opens one effect field that belongs to its row. Enter gives the effect and closes the field, as Enter does
  for a condition. Escape leaves it.
- In Conditions, the arrows move in the grid and letters go to the condition that starts with them. Space changes
  the condition. Enter changes it and gives the keyboard back to Amount.
- `C`, `E`, Alt+C (concentration, with one target at most), Alt+A (the row's turns) and Alt+S (`Cast`) act on the keyboard's row.
- In Edit each value has the shared stepper. The maximum is locked while the sheet's sync is on. `Heal` shows
  only in Setup.
- The live total opens in place from the initiative number, or in Edit. One draft belongs to both. A wrong
  total stays with `Enter a whole number.`, and the last valid total stays in the order. When the row that has
  the turn gets a new total, it moves at the end of its turn.
- Death saves show at 0 HP for a player, and for another row when a count is recorded. In the fight they are in the
  head of the card: three circles for `Saved` and three for `Failed`. A press on a circle sets the count, and a
  press on the last full one takes it back.
- `Roll` says what the die means: `Success`, `Failure`, `2 failures` (a natural 1) or `Back at 1 HP` (a natural
  20). It marks nothing. Enter or `Mark` does, as one step, and Undo asks again (`encounter_run/dying.rs`). The next
  step of the fight ends an answer that is not marked.
- Damage to a hero who has 0 HP offers `Mark 1 failed save` in the row until the next step. Splat never counts it
  alone: the DM knows whether it was a critical hit, or whether it killed.
- With three failures the row says `Dead` and the hero has no more turns, until the DM takes a failure back or
  gives HP. With three successes it says `Stable`. A failed save that the DM marks after that sets `Saved`
  back to 0. A press on a circle sets that count and nothing else.
- The answer ends when the counts change before the mark, for example from the sheet. With several targets and in
  Setup `Roll` shows the die only.

Lookup or Notes in the panel's place has the head of the card above it (`live::beside`): the name, Amount and its
buttons keep their place. The actions follow in one line. Those that fit are buttons, and the rest go in
`+2 actions`. Ctrl+Shift+D opens Dice there.

**Changes from the encounter.** Count all the changes that Edit shows, including a new name,
starting conditions and a note. An NPC’s own name and loot are not changes to the creature.
For a single change, show the bonus or speed when available, else `Changed`. The card lists each with its printed
value. Add by hand what Splat cannot apply; attack and damage changes are `in Splat’s rolls`. AC, maximum HP and
the initiative bonus show in the stat block itself.

**The copy in the fight.** A fight keeps the stat blocks it started with. When the file is different, the
panel's footer says `This stat block uses the copy from the start of the fight. Cinder Wolf.md has changed.`
with `Read the new version`. A changed file is a warning, and a file that Splat cannot read is an error.

**The strip** on other pages has the encounter, the state, whose turn it is, who is next, a conflict, an unsaved
run, the reminders and `Back to fight`, `Back to setup` or `Back to results`. `Next turn` stays at the right
edge. `Undo turn` shows only while the newest step is a Next turn (`strip.rs`). A refusal shows there in words
too.

### Effects and turn reminders

An effect is words that the DM pins to one or more rows, with or without a time. The dock's field and Other
effect in Conditions share one draft for each row and one reader (`Condition::read_for`). A refused effect
keeps its words. Both fields show the reason until it no longer applies, the DM edits, clears or
submits the draft successfully, or the selection changes. Number names alike when they differ only
in English letter case or spacing.
Use that same comparison for a named turn. If several rows of a saved fight match, refuse the effect.

| At the end of the words | Meaning |
| --- | --- |
| `10 rounds`, `1 minute` | Counts down at the end of the bearer's turn |
| `on its turn` | A reminder on each turn |
| `3 uses` | Uses that the DM spends |
| `recharge 6`, `recharge 5–6` | A recharge on a d6 |
| `at 20` | A reminder when the turn passes that count. It is the first of the turn's reminders until the next turn (`State::said`) |
| `, start of turn`, `, end of Mara’s turn` | The turn that moves the rounds, uses or recharge. With no time it covers one turn |

The round keeps the count that it reached (`State::count`). It only falls in a round, so each count is said one
time, whatever the DM does to the totals. A count above the first creature is said with the first turn.

An official condition's name with a time is that condition with a count. One state machine moves an effect:
`effect::Time` holds its states and `Effect::step` is its one move function. A stat block gives its own counters
when the creature joins (`effect::from_stat_block`): legendary actions and each `(Recharge X–Y)`, which come
back at the start of its turn, and each use per day.

Words read `Bless 9`, `Bless · last round`, `Bless · time is up`, `Legendary actions 2 of 3`,
`Fire Breath ready` and `Fire Breath spent`. On the row that has the turn, an effect of that turn comes first. A
counter that is full does not show in the roster. The row's menu has the same moves under `Counters`.

A recharge or daily limit belongs to the action that lists it. When two actions have the same name,
the card and the roll use the paragraph and list item to find the right counter. The title, shortcut,
highlight and repeat use that same place, even if the dice match. Copies of the whole rule share one place.
For counters with the same name, show the DC when it distinguishes them. Otherwise number them in printed
order. Use that label on the roster, card controls, menu, Conditions, Log and Undo.
The first roll or ruling spends the use, even when the DM stops the action and later chooses Full or Half
on a target’s row. A correction keeps the original action. Its other targets share the cost and cannot
restart concentration after it ends. An action with a recharge or with uses per day spends one, and one under
`Legendary Actions` spends a legendary use, or as many as its own item says: `(Costs 2 Actions)`, `(Costs 2 Uses)` or
`(Recharge 5–6; Costs Two Actions)` (`Run::uses_of`). A comma or a semicolon can separate the limits, in either order.
When both limits apply, spend both together.
The creature rolls for recharge and regains its legendary uses at the start of its turn. Daily uses stay spent.
The counter `Legendary actions` can be from the stat block or
typed by the DM. One Undo step has the uses and the concentration that the roll starts. In one turn, a spell, a save
or a legendary action spends its use one time, also when the DM arms it again after a pause. The fight
keeps the paid actions by actor and printed place, and each recharge result by its counter, until the next
turn. Undo and Redo move them with the spend or turn. When an older file opens, use the current turn’s Log
and reminders only for unique counters with matching counts or results. The next save writes these records.
An attack with uses per day
(`Spear (2/Day)`) spends one for each attack. A spell that its caster still holds spends no more, but a legendary
action that casts it does.
The card shows `Ready` or `Spent` on the line of the action's name. Undo names both the action and the
creature when the DM marks it spent or rolls its recharge. At the start of the turn the header's reminder says the
roll: `Fire Breath: rolled 3, still spent`. For that turn the row says `recharged` or `still spent` (`spent` in a narrow row) in place of
`ready` or `spent`, and the card says `Recharged` or `Still spent` (`effect::rolled_now`). After damage to a row that concentrates, each hit adds one save,
saved with the run. The oldest shows first, and the menu says how many more are due. A failed save or the end
of concentration ends them all. Another row's step ends none, and Undo of a hit takes back the save it added.

### Rolls

Rolls in a fight are one state (`Dock` in `src/encounter_run/rolling.rs`): the armed action, each target's save,
share and badge, and Amount.

**Arm and aim.** Press an action's name, or Ctrl+1 to Ctrl+9, to arm it for one attack. A press on a
number rolls only that number. Each row then shows the chance to hit it, and the pointer over it is a
cross. Click a target to attack it, with Shift for advantage and Ctrl for disadvantage. `Stop attack` stands
under the hint or the verdict, beside the ruling (`Stop action` for an action that asks for saves, only `Stop` in a
narrow panel). Escape, that button or
another action ends it. So does Ctrl+Z when no target is left to take back. So do a conflict review and an Undo
that removes one of its rows, and the notice says so.
A party member's own attack asks for the damage, with `Roll for them`.

**An attack.** The verdict, the total and the damage are one line in `Title`, so that the DM can read it from a
metre away: `Hit  17 vs AC 13  10 damage`. It takes the place of the action's help and moves nothing. A natural
20 always hits and a natural 1 always misses. Their die (`kit::d20`) stands in place of the total, before a gold
`Crit` or a muted `Miss`. The words `Natural 20` stay in the help, the accessible name and the log. With no
known AC, the total stands alone and there is no verdict. A hit, and a total with no
verdict, put the damage in Amount. `Make it a miss` (`M`) and `Make it a hit` (`I`) are the DM's ruling: one
press changes the verdict and takes the damage away or gives it back.

**One key goes on.** Enter does the next step: it rolls against the keyboard's row, rolls a save's damage,
applies the damage, and ends a miss. The button that does the same shows `Enter`. Where the action's controls do not
show (the Log, Prep, Conditions, Edit), that is the main button beside Amount, and it says `Roll damage` for a
save. When the attack is applied or missed, its action is no longer armed, so a click only shows a creature and no
key deals the damage twice. `Bite again against Cinder Wolf 2` or Alt+Enter repeats the attack
on that target in one press. Show `Normal roll` below the button, even after advantage or disadvantage.
For a player's own attack show `Player rolls` and wait for their result. The accessible name includes
the same words. Enter applies the damage. To roll with advantage or disadvantage, use the card.
Offer the repeat only while the last target stands alone and Amount is empty. To choose a different
target, use the tile or Ctrl+1 to Ctrl+9. The keyboard starts at the previous target.

**After the damage.** The row and the panel show the change (`−10`) beside the new HP until the next step or
Undo. No roll and no save result stays beside a number that it did not make.

**A save.** Click each target, the caster too. A creature with a modifier rolls at once. A player or a creature
without one shows `Save? Failed · Saved` on its row. `F` and `H` answer for the row that the action's hint names, and
the keyboard goes to the next one. With Notes open, a letter outside Amount
is a word for the note, so the hint names no key there (`Run::letters_are_keys`). `Others failed` records the rest. A made save takes half or nothing by the
spell's rule. `Roll damage` rolls once for all targets, and `Reroll damage` keeps the marks. Each row shows its
own share, and Enter applies them all. For a single target the DM types the exact damage. A later
`No damage` ruling sets that share to zero until the DM types again. With several targets, editing
the shared total keeps the ruling and its place in Undo. A narrow row keeps the room
of the answers for the result, with the number first and the full explanation in the hint.
While damage waits for a ruling, Apply has no Enter key. The card, strip and Log name the next
save and show the keys that can answer it. A refused Enter lists the names and keeps the keys.
For `+` and `=` the instruction says what Enter does to the targets even during a save.
The result on a row is a button that asks for the ruling again.
Its hint and accessible name give the ability, action and DC. When a concentration save also waits,
show the ability with the result where it fits (`DEX saved (16)`). A click
on the rest of a row that the DM ruled on does nothing, and the row's hint says so: only Ctrl+click and Space take
that target out. A click still takes out a target whose save Splat rolled. While a save action waits, a double click
on a row, an answer or a result is one act. A press on `Save?` or between its answers does nothing.

**Undo of the damage** gives an attack or a save back as it stood before the step: its rolls, its targets, the
number in Amount, and a spell that has not started.

**Defences.** When the target's stat block names the damage type, the row's menu offers the changed number
(`Use 6 in Amount`, or `Use 6 for this target` in a save). When words limit the defence, the menu gives both
numbers, `Use 10 in Amount: it holds` and `Use 20 in Amount: it does not`. Typing an amount clears the choice.

**Questions.** When a part of the damage has a condition that Splat cannot answer, a menu at the target asks
`Which applies?`, with the dice of each answer and `Cancel`. An attack asks only after a hit. The menu
has the keyboard, and Amount gets it back. `None applies` is the first answer, because Enter takes the first one.
After an answer with no dice for an attack, Undo asks again (`Undo: answer for Cinder Wolf 2`). A typed
number or a miss blocks that, until the DM clears the number or changes the miss to a hit. Enter, `Stop attack`,
another action, a key that leaves the target and the next turn end it.

**Concentration.** Arming a spell changes nothing. The first roll, or a recorded hit, miss or save, starts
concentration and ends the earlier spell. `Cast` does it for a spell that rolls nothing (Alt+S).

**Inspiration** follows the campaign's rule: advantage before the roll, or one die rolled again from the row's
menu. The run remembers a spent inspiration until the sheet shows none.

**Free dice** stay at the panel's foot. Number each successful free roll since the fight opened,
so the DM can see another roll even when its faces repeat. Show the expression, faces and one total.
Keep the total whole and the log sentence unchanged. A card's own roll shows with its total. `Apply 17 to…` puts a damage
total in the chosen row's Amount and applies nothing by itself.

A right-click, Shift+F10 or the Menu key on a number or an attack opens `Roll`, `Roll with advantage` and
`Roll with disadvantage`. The menu stays inside its pane. Close the menu when the fight advances, the
selection changes or a sheet read replaces the roll. Keep it open when a sheet update leaves the same
roll in place. Enter still chooses the mode, even if the DM has typed damage in Amount.
If the DM is writing in any text field outside the fight, choosing a participant’s roll during combat
puts the keyboard on the card heading. This includes note editors, the Log line, fields such as
Occupation, Search, Find and Replace. A digit goes to Amount. Down then Enter aims the attack.
Escape stops it and leaves Notes or Lookup open. These keys leave selected words intact.
If a field of the fight or a roll number had the keyboard when the menu opened, it keeps it while
it stays visible. This includes Amount and Dice. Shift+F10 on a number opens its menu again.

Escape from the menu returns to the opener. If the roll changes or disappears, give the keyboard
back to the search, Find or Replace field that had it if that field is still on screen.
Do the same after choosing a preview or a roll outside combat. In **Replace with**, ignore the
first Enter, even after an arrow key. Editing or leaving the field ends this protection.
If the roll changes during combat and no such field can take the keyboard, put it on the heading
of the card, even for a roll in Lookup. Enter and Space do nothing there. Up and Down select
another row and go to Amount. An arrow that cannot move leaves the keyboard where it is.
Click Amount to return to it, or press A when Notes is closed.

**The stat block on the card** (`src/gui/pages/reader/entry/combat.rs`) reads as one document. `Stats`,
`Actions`, `Spells` and the other section names above it jump within it, and the active one has an underline.
AC, initiative and speed stand together, then the abilities, then `Skills and details` in a fold. Spells stand
in two columns by their printed frequency. A press opens the spell in place, with its numbers at the top, a
targeting button and a link to Lookup. Use the cast level for the numbers, and put the printed level before the
rules when it differs. Pips show each use, and the arrow beside them gives all uses back.

**Every reader prints an action whole.** One function (`stat_block.rs`, `action`) prints it for the card,
Library, Lookup and a pin: the icon, the bold name with its recharge or uses and its number in a list, then
the note's own paragraph with its links. The attack bonus and the dice in it are roll numbers. Find therefore
marks the words where they stand. In a fight a press on the name arms the action, and the line shows its key.
In the other readers a press rolls it, a save rolls its damage only, and the foot of the pane says the answer.
The initiative and the dice of the hit points roll too.

**Rules text rolls and links.** In an entry that is not a campaign note, dice with a number before them
(`8d6`) roll (`Markdown::rules`). In a built-in or package entry, the name of a condition and each name after
`See also` link to their rule, with the link card. These links keep the colour of the text and have a faint
line, so that the rules stay calm. The words that the DM writes get no such controls. In a fight the stat block
and an open spell keep these links. The dice of the spell are the buttons above its rules. A name in
parentheses is a section of the chapter before it. When two rules stay possible, the name is plain text. Dice
that no roll can have whole (`6d6 × 10`) are plain text too.

- An action is a paragraph or an item of a list. The items of a list are actions when each starts with a bold
  name and a full stop and one of them rolls: `- **Toll.** …`. Each then has its own roll and counter.
- A spell list shows one tile for each spell under its label. The name opens the spell. `Roll` stands
  below it for each effect.
- Resolve a spell from the creature's own references before its name. Two sources can hold spells of one name.
- A name that no entry matches goes on `Not found in this content:`. A spell that no list shows goes on
  `Spell descriptions:`.

### Arrivals

`Add to fight` (Ctrl+G) opens one scroll column in Setup and in the fight: one search for creatures and
groups, the party members who are not in the fight, and the encounter groups. An addition writes the run file
first, and a refused write keeps the roster and the typed words. Undo returns the creature form or
the group’s typed total if the DM has not started another entry there. Redo uses the original arrival
and keeps later edits and clears. A restored creature form recovers as a draft after a restart.
While the panel is open, omit the long hint so it cannot cover the first group or the empty state.
An icon still gives its name.

- **The search.** `Find a creature or a group` starts with the groups of this encounter, the groups of tonight's plan
  and the creatures that fight now (`Another Cinder Wolf`). For typed words it gives those groups first, then every
  creature of the campaign, then the other groups. An NPC already in the fight has `Show <name>`,
  which selects that row in Setup or in play. When creature names match, keep the
  same file label as the encounter finder in the list, the chosen form and the spoken Add action.
  In the Log, Undo and Redo, keep the file label from the choice and the creature’s number.
  This also applies when the DM adds a creature from Lookup or Library.
  `Make up “words”` adds a creature that has no file, and
  `Make a group with this name` opens the editor.
- **A creature.** Its Count, HP, AC, Initiative and Side show, with the stat block's values as hints. The
  keyboard goes to HP. `Reset to defaults` clears the edits. `Discard creature…` asks before clearing
  the choice and its edits, then returns the keyboard to search. The reason for a blocked Add stands above the
  button and keeps its line. A made-up creature needs HP.
- **The party.** `Party not in the fight` offers Add for a member who has no row and `Mark present` for one who
  is absent. A member joins with the HP that the session carries. In the fight, a blank total rolls for a new
  member and puts an absent one last. In Setup it stays blank, as for the other players. Setup also names the
  members who have no row, with `Add`, and the encounter list says `5 of 6 party`. This Add checks every
  total before anyone joins. A refusal names the member and keeps all totals. One Undo takes back the group.
  For namesakes, show the file clue beside the status and in Setup. Include it in the names of the total
  and action, and in any error about the total. Undo returns each member’s typed total to its field.
  Keep the roster numbers in the Log and Undo. The row menu shows the number and the sheet file in
  Setup and during play, including after a pause.
  Redo uses the original totals and keeps later edits for the next Undo. An absent member who already
  has a total keeps it when marked present. Otherwise the row menu, Alt+A and Setup’s `Here` use
  the same total and validation as `Mark present` in the panel.
- **Groups.** Show the groups of this encounter, then tonight’s plan, then those the DM found.
  Give the number shown and the total this encounter can find. Point to search for the rest.
  If all groups belong to other encounters, say so. When groups share a name, keep the file clue from the
  search in the Log, result, tie and Undo. Each group has a handle to drag to the roster, its side and count,
  the XP it adds and the new rating (`Adds 150 XP · Fight after: XP 450 · Low`), its members, the total and Add.
  When some enemies have no known XP, keep a positive subtotal visible as `Adds at least 150 XP`.

The total's hint says what a blank field does: `Side` joins the side's initiative, `Roll` rolls it and `Total`
requires a number. Check the first member of each roll. A side that already has a total needs no bonus.
Show `Total` if any required bonus is missing and `Side` only if every member can use an existing total.
Add, a drop and Enter use one step (`add_group_from_panel`).

A member that is missing, unread or invalid stays out. Its fault stands under `Cannot join` with `Edit group`,
and with `Campaign → Packages` when a package is missing. Add then says how many join (`Add 1`). When nobody can
join, the total is blocked and the handle does not drag. The field gives the reason on hover and
omits the hint about a blank total.

The result names who joined and their initiative with its roll: `Cinder Wolf joins at 9 (7 + 2).`
In Setup and in play, use spare space below the arrivals before covering any roster row. It has no
Undo on the Run page, because the header has that one. The new row shows `New` beside its HP until the next
step, where a changed row shows `−13`. On a tie the result offers `Move A before B`, which puts the arrival
before the whole block of one roll. If the action is too long, shorten both names and keep their
numbers. Hover or focus the action to read both names in full. It ends with the next step. A row that is waiting to move has no place yet,
so nothing moves before it. A result made on the Session plan or in the Library shows there, with Undo.
Undo and Redo name a single arrival as it appears in the roster, including its number. For several
copies, give the count and name. For a prepared group, use its name and the same file clue as the search.
Keep the file or folder in a short Undo label.

### Saving and closing

A run saves by itself after each step. An addition from the plan and an Undo write first and change the fight
after.

| The file | The run says | The DM can |
| --- | --- | --- |
| Changed on disk | `<file> changed on disk. Choose how to keep this fight.` | `Save as a new file` or `Replace the file with this fight`, then `Replace file` |
| Changed again before confirmation | `<file> changed again. No file was replaced.` | Choose again. Splat keeps the fight open and the outside file intact |
| Gone | `The run file is gone. Save it again, or close the fight without it.` | `Save it again`, or close |
| Ordinary save failed | The fight name, file, cause, how to fix it and a notice that Splat will try again | `Open folder` goes to the folder of this run file. Restore write access or fix the other cause. The message stays without `Dismiss` until the save succeeds |
| Undo or Redo could not write | The fight name, failed step, file and cause | `Open folder` leads to the fight’s folder. Fix the cause and retry the named step |
| Copy or replacement failed after a change on disk | The fight name and error stay with the file choices, without `Dismiss` | Use `Open folder`, fix the cause and choose again. Splat never retries either action on its own. Each replacement needs confirmation |

The confirmation for `Replace file` repeats the filename and the reason for the choice, even when the menu
covers the original message. `Save as a new file` keeps the other file and goes on in the new one. It is a copy with a number (`Copy 2`), and
the list marks the other file `Changed on disk`. Never make a run folder again that went away.
If only the file is gone, `Save it again` gives the fight a new file and ID. If the run folder or its
parent is gone, name the folder to put back and keep the fight open with its unsaved changes.

**Pause fight and Close fight** act at once when the fight is saved and nothing waits. Else one dialog says what
would be lost and offers `Back to fight`, `Pause now` or `Pause and lose changes`, and `Save as a new file` for
an unsaved run. Name the unfinished fields and each character whose changes were not sent. Add
`Connect D&D Beyond` or `Review conflict` where it helps. While a sync change is not confirmed the close waits,
with the reason. A close returns to the page that opened the fight. In the list of encounters the fight that can
go on is the selected row, so Enter resumes it. After the end no row is selected until the DM moves.

Two paths to the same folder give one row for the fight. Keep its original save path and skip
the folder question when only the spelling changed.
If sync changed the run folder, ask before pausing a fight or closing a setup or result that will stay on disk.
For an ended fight, explain how to see the results in History. Keep them open until the DM chooses.
Name the original file with its path and offer `Open folder`. Let the DM go back or close and edit
the run folder in Campaign. Suggest the original folder unless the DM has already edited the field.
Keep the file in place. Only Save changes the folder that Encounters and the DM screen use for Resume.

**End fight…** asks for an optional outcome and says which numbers are not applied. Enter ends the fight.

**The results** have the title, the outcome with the XP, `Continue fight` and `Close fight`. While the
ending is the newest step, `Undo: end fight` takes the place of Continue. After Continue from History
and its Undo, show why Redo waits even when the DM can undo the ending. When two saves share the fight ID, show
`Keep one file for this fight.` under the header in place of `Continue fight`. Under the results,
name the file to keep and the copies to move out of the folder. Offer `Open folder`. Give the
same advice if Continue or its Redo finds the copies before the list loads. On Continue and its
Redo, check that the original file is the only save for this fight, even while the campaign loads
after a restart. If the folder is missing or unreadable, ask the DM to put it back or restore
access to it. An open fight keeps its original path. Give the reason under the results and allow
a retry. A later fight or rest blocks both [Continue](encounters-and-runs.md#running-an-encounter-as-dm)
and its Redo. Show `This fight cannot go on: a later fight or rest was played.` under the header.
Put the hints for Undo and Redo above the buttons on hover and keyboard focus so the reason stays
in view. The next End starts with the unfinished outcome if there is one. Otherwise Continue
offers the last saved outcome. Undo of End removes that outcome from the Log. It returns to the
field as a draft unless a different draft is there. Continue also keeps an unsaved ending as a
draft. Until the continued fight saves, keep a local copy even of a suggested outcome.
Undo of Continue and a restored fight file keep a different draft separate from the
recorded outcome.

The body shows `Final state` with the fight's own rows, then the rewards. Beside the heading,
`Show rewards` takes the keyboard and the view to `Copy rewards`. When the fight has loot, the
button says `Show loot and rewards`. Give the number of loot lines ready to roll beside it.
Beside the results stand the open sync blocks and the Log or Prep.

- `Copy loot` copies the whole list. `Roll` rolls one line, and `Roll all` every line that is ready. A line
  whose table is missing says so. A roll names its table and its dice. Undo and Redo of one line
  name both the table and the holder, even when that line rolls more than once.
- A creature still standing keeps its unrolled loot in a closed fold. Count only creatures that
  still carry something. Show rolled items above the fold with the other rewards. They go into
  Copy loot and Add rewards.
- `Copy rewards` and `Add rewards` give the loot and the XP. Add rewards writes them to the session that owns
  the fight, with `Include XP` and its own Undo. It says how many lines it will mark as not rolled. A fight of
  several sessions asks which, or shows the one that already has the rewards.
  A fight of no session offers `Open in Timeline`.

**Sync in a fight.** One button starts or stops sync for every linked character (`Start combat sync`,
`Stop sync`). A stop with unsent changes asks first. When all linked sheets are off, show `Combat sync off`
once for the roster and beside the selected sheet's age and HP source. In combat, put it by the HP
heading. Use `Sync off` there when the states need the room. In Setup put it below the list.
Keep messages for a signed-out account, unsent changes, a conflict or a sync error. Keep individual
exceptions on the affected rows.
A conflict shows both values once, on that character's
card, with `Use D&D Beyond’s value` and the button that keeps Splat's. The choice is a named Undo step. A sheet
that lost its access, a failed read or a conflict affects only its own row. In the window’s close prompt,
give each conflict a `Review <name>` link to that participant. Show shared advice once as plain text.

## Sessions and the timeline

### Notes from before Splat

A session folder can have notes that Splat did not make, for example in an Obsidian vault. While the campaign has
no session, the Session page lists them all in a box that scrolls: number, date, title and the file with its
folder. The list uses the width of the page and fits as many whole rows as it can above the buttons.
Page Up and Page Down move by that many rows. A long path keeps its end, so the file name
stays in view. The screen reader names the file and gives the number, any repeat count, date and title
from the row, or says `World note`. Below the list, before `New session…`, the button counts only the numbered notes,
even after they scroll out of view (`Use 2 numbered notes as sessions`). Splat writes only on the press.

- The file name determines which notes can become sessions (`sessions/old_notes.rs`). The list uses the
  number, title and date from the note. The file name supplies only missing values.
  A name gives a number when it is one, starts
  with `Session`, `Sitzung` or `S` and one, or starts with one and a separator (`12 - The Mill`). A date with the
  year first is a date, wherever it stands. In doubt, as in `12 March 2024`, `2024 Mill` or `100 NPC names`, there is
  no number, and the row says `World note`. When a number repeats, each row says `twice` for a pair
  or gives the number of files for a larger group.
- The list has no file of Splat's own, such as `Timeline.md`, and no copy that a sync tool made after a conflict.
- When no name gives a number, the page says which names do.
- The act adds `session_id`, `session_number`, `session_title` and `session_date`. A property that the note has
  stays as it is. All the files change, or none does. The words of the last read count, so an edit from
  before it goes along. A file that changed after that read takes no part: Splat says why, and offers
  `Use the rest as sessions`. This retries only files left from that review. If a repair changes a number,
  title or date, show the file and the new values before the DM tries again. Keep the button after another
  failed attempt while files remain. If only new or renamed numbered notes remain, name the first
  skipped file even when the retry imported other notes. Explain that
  reviewing them takes one Undo per import before editing. Name `Undo use as sessions` and warn
  that Ctrl+Z also takes back intervening changes. Never include a new path in a retry.
  When a file stops the change, a retry, Undo or Redo, name it with its path in the session folder.
- Undo gives all the exact files back. If a file changed or a new session has work that needs its ID,
  keep all the files and say why. Redo gives the same IDs. Unsaved words stay in their draft, including
  words typed while the files change.
- More than 100 files are written on another thread, and the page says so in the place of the buttons.
  While Undo removes session IDs, play, recording and new event links wait only for those sessions.
  When the write ends, clear that wait from the recording shortcut and page messages. Keep any
  newer message, result or Undo.
  The DM can stop a recording, add an event with no session or choose another session.
  Undo and Redo check each session link they would put back. If a session has gone, a change of
  session leaves the event where it is. To undo a deletion, the DM can restore the original session
  and try Undo again, or choose **Restore without missing links**. Redo of Add puts the event back
  straight away. If a session is missing, say so and omit its link. Keep the event’s words, its place,
  the surviving links and any unresolved ID the file already held. A new session with the same name
  has a new ID.
- The number of a first `New session…` follows these notes, also when the DM does not use them.

### Preparing a session

**Header.** The session picker is the page title (Ctrl+Shift+O). It shows the number and the title once
(`Session 18: The drowned bell`, or `Session 18` with no title). Search, the Notes panel, warnings and questions
use the same name. After it stand the word for where the session is (**Play**, below) and its date, a quiet
button (**Edit date**). The actions are **Record**, **End play** in play, and one bordered act, **Play session**
or **Return to play**. The menu at the end holds the rare acts: **New session…** (Ctrl+N), **Templates**, **Show
party** when it is hidden, then **Rename…**, **Switch play to this session** and the delete. The picker and the
actions stay in place above the panes when the view changes. Beside Lookup, wrap the actions below
the title before cutting the title. While the open note needs a choice or could not be
saved, other sessions wait, and the header says why.

The header picker gives each session one line with the number and title, its word when that is not **Played**, and the date
at the right. It is as tall as the window lets it be. From twelve sessions on, a quiet column at the left names
the month beside the first session of each. The month is no line of its own, so no row moves when the search
changes what is above it.

Where the number alone could mean two sessions, keep the title. If both the number and title
match, include each file’s path from the session folder. Keep it with the name in warnings,
Undo, Back and Recent. A picker or list can put the path on its detail line beside the date.

**Details.** Number, title and date are one form with one save. **Rename…**, F2 on a session row and the date
button open the whole form with the focus on the field that the DM asked for. The form takes the place of the
picker, the date and the actions of the header. A running recording keeps its controls, and the question before
a recording opens there too. The date takes `YYYY-MM-DD`, `today` or a day and a month, such as `3 January` or
`Jan 3 2027`. Without a year a **Planned** session takes the next such day, and each other one the nearest. While
the DM changes the date, the line of **Last time** gives the day in full. When the form cannot be saved, that line
says why. It has its room also in the first session, so nothing moves. The file keeps `YYYY-MM-DD`, and a refused
save keeps the words that the DM typed. Splat guesses nothing in a date that stands in the file. Up and Down step
one day. **Save session**, Enter and Ctrl+S in a field save all three. **Cancel** discards the changes.
Escape does the same while the session is open. If the note or folder is unavailable, Escape keeps the
changes in Drafts. Undo of a discard stays until the DM changes a field again. It opens the original
session with its details. If the session is missing, restore the form and wait for that session to
return before saving. If another note needs a decision first, keep Undo available.
Another page, another session and a restart keep the changes. The note saves on its own: while the form is open,
its state says `Note saved`. A save is one act on the note: the details and the heading that Splat wrote change
together. `Renamed “<old>” to “<new>”.`, with the new date when that changed too, has an Undo and a Redo. The Undo
keeps a title that changed since and says why. The file keeps its name, so each link still leads to the session.

**New session.** The form has **Title (optional)**, then **Number** and **Date** side by side where they fit,
then **Template** with a preview of the headings. The template starts at the last one used in this campaign. The
date starts at the next likely day: the last session plus the usual number of days between sessions, and never a day
that is past. Where two columns fit, the last session stands beside the form, read-only, with the controls and keys
of **Compare**.
Above the buttons stands the new file's path, or the reason that the form must wait. Enter or **Create session**
creates the note from the template as it is on disk and puts the caret in it. Escape keeps the fields; after an
edit, **Discard** takes the place of **Cancel** and has an Undo. While the first session waits,
**Continue session draft…** opens the same draft as Ctrl+N on the empty Session page.
Its menu, the DM screen, Timeline and the Notes panel use that name too.
When another campaign claims the session folder, show **Edit session folder** in place of
**New session**. From another page, **Check session folder** opens Session for repair. Keep
existing drafts available and let the DM create sessions when only a subfolder is affected.

**Left panel.** One control has two buttons: the icon shows or hides the panel (Ctrl+Shift+\\), and the menu
chooses its view. The menu names the open view, and says **Panel** while the panel is closed. The view and its
state are kept for each campaign, also after a restart. Until the DM chooses, the panel opens by itself when
there is room.

- **Compare** shows another session, read-only (Ctrl+Shift+P chooses it; Alt+Page Up and Alt+Page Down step to
  an older or a newer one). It starts at the preceding session. Each draft keeps its comparison and each
  reference its scroll position. In a narrow panel, keep each stage and date close to the title above it.
  Hover over a cut title or move to it with the arrows to read the full name before choosing.
  The picker is the title: a first heading that repeats its words does not show, and
  **Last time** leaves its line to **Carry over** while the panel shows that session. **Open** opens the reference for editing, at the current Find match. A change
  of the reference moves neither the draft nor the session in play.
- **Editor** is a second editor of the same draft, with its own caret, scroll position, folds, find and
  **Markdown**. Where two columns do not fit, the editors stack. Share the space left after Find or Replace
  between both editors. Keep both carets and the party bar in view.
- **Outline** shows the headings with the links under each one. See below.
- **Canvas** places World notes beside the draft ([Canvases](#canvases)). It has its own splitter width, half of
  the page at first. Without a canvas it has the width of the other views. **Insert link** on a card puts the link
  in the session draft.
  With no caret, add one line per link at the end of **Plan for tonight** until the DM moves or edits.
  Scroll to the link, mark it briefly and put the caret just after it.
- **Recordings** holds the audio, the transcripts and the processing ([Recording and
  processing](#recording-and-processing)). The count of recordings beside **Events** opens it too.
- **All sessions** is the searchable list, with **New…** over it. Ctrl+\\ opens it with the open session in view
  and the keyboard in the search, whose words are selected. The same key closes it and gives the keyboard back
  to the open details form, else to the note. It stays open when the DM chooses a note, except in a window that has no room for it beside the
  draft. Without a selected session the page shows the list. Each row has the date first on its second line,
  then its state. A match in the note's text shows its line there too, in plain words with the match marked, and
  opening it jumps to that match. The line starts and ends at a word; a text without spaces is cut between two
  letters, so the match stays in the row. A match in the target of a link shows the target: `Reeds (ferryman)`.
  A match in a comment shows the words of the comment.

The search reads the folder's word index, never the notes. A session matches when each word typed is part of a
word of its label, its date or its text. The five views other than Canvas share one saved width: automatic up to
640 px, or as far as the DM drags the splitter. The draft fills the space that is left.

**Outline.** The outline and the `Sections` menu below the draft use the same jump. A jump to an empty section
puts the caret on a blank line below its heading. **New section** adds a heading after the selected section, or
at the end. The two arrows move a whole section past its sibling. Each is one step of the note's own Undo.
Under **At the cursor**, **Insert link** adds a link in the draft or uses the selected words as its label.
**Make storyline…** makes a World entry from the unfinished task at the cursor. Below the list,
**Pin selected section** puts that section on the DM screen. Its heading must be unique in its note.
**Show in play** makes it the live section. Repeated headings are numbered
(`Tower · 2 of 3`).

A new note starts in its empty [plan section](#the-sessions-plan), else in the first empty section, else at the first
prose.

**Play.** A session is **Planned**, **In play** or **Played**. **Played** needs a record of its play: words
under **What happened**, a recording (also when its audio is deleted later), a fight in the timeline (also one
that the DM recorded by hand), or play that ended. **Planned** is the newest session, or
one of today or later, with no such record. Any other session has no word: a past date alone proves nothing.
The header shows the word, and **In play** with the mark of play. A row of **All sessions** leaves out
**Played**, which most rows would say.

**Play session** makes the open session the current one and opens the DM screen on the chosen heading. It does
not change the date. A play, a fight's start or resume, and the start of a recording choose the same current
session: quick notes, World Log lines, rests, fights and events go to it until play ends. To open or create
another session does not change it. **Switch play to this session** is in the other session's menu. The play bar
shows the session's name, **Notes**, a paused fight and **End play**.

During play the button on the Session page is **Return to play**, with **End play** beside it when the open
session is the one in play. The result `Play of “…” started.` has an Undo. It puts back all of the state from
before: the session is **Planned** again, or the other session is in play again. It refuses with its reason
while a fight is open or a recording runs, when something was written in the session (its note, its events,
its amounts in Trackers, a recording), when a long rest counts since then, and when the other session has no
note now. `Sessions::start_stays` is the one answer. An event or an amount that the DM takes back does not
count. The Undo stays after **Show in play** for the same session. **End play** waits while a fight is open or
a recording runs. It opens the session where the DM last was in its note, and the result `Play of “…” ended.`
has an Undo that plays it again from the same section. When a fight waits in its setup, the result says that
it is still open. The result has the next steps, and none of them runs by itself:

- **Add 2 events and 1 new note** puts what the evening made in the note, in one act with an Undo. The session's
  Timeline events go under **What happened**, each with its result. Links to the World notes made since play
  began, with or without a type, go under **People and places**. A section that the note does not have comes at
  its end. A note from before play stays an old note when it gets a type, or another name in Splat, and a new
  note stays in the offer. An event stays out when the section links it or has its line: one line stands for one
  event. A World note stays out when the section links it by any words. The row of the event in the plan says
  `In notes` by the same rule. The press uses the names and results of that moment. Splat remembers the new
  notes until the next play begins, another campaign opens or Splat closes.
- **Write what happened** puts the keyboard on a new line at the end of **What happened**.
- **Prepare the next session** opens the New session form. Only the newest session has it, and it goes when there
  is a newer one.

Every session shows that result until the DM took its steps, closes it or plays again. The result of
**Add 2 events and 1 new note** takes its place, with the steps that are left. Its Undo gives the first result its
steps back, and Redo takes them again. When play begins, both make way, so the next **End play** leaves one message.
When the open note waits for a choice, that note stays.

**Play session** asks first in two cases: the session was **Played** and its date is past (**New session** or
**Play again**; a session without a readable date asks nothing), or the play of another session waits
(**Resume session** or **Play this session**).

Starting, resuming or continuing a fight uses the same checks. A start from the DM screen or an explicit
choice puts the named session in play as soon as setup opens. When the plan and the destination differ,
name both and ask which takes new notes and events. Show the paths from the session folder when both
sessions have the same number. Pair each action with its session in button order. If the choice changes
starting HP in Setup, show both values for the players who differ. Ask before opening the fight. Cancel and Escape
leave play, both notes and the Timeline as they were. Setup adds no event.

The campaign keeps the last session and live section. After a restart that session opens, still **In play**,
on the Session page, the DM screen and in the Notes panel. It comes before a form that the last run left open:
the form stays a draft, and a line at the foot of the page leads back to it. When no play waits, the three
show the session whose form was left open, else the session of today or the newest. After **End play** of
today's session, also after a restart, the newest one comes first when its play did not end yet and its
date is not past. Words in a
note do not change which session is shown. The notes stay with the evening: Ctrl+J
writes in the open session after its play ended, also after midnight, but only until Splat closes, else in the
session of today. When a session of
today was not played yet, Ctrl+J leaves the evening of an earlier day for it. **Resume session** and
**End play** stand in the header, in the play bar and in the Notes panel, which
shows no other session while the offer waits. During a fight that goes on after a restart, the panel shows the
note of its session and takes new notes for it. When that fight ends, the panel stays open with the offer.
Otherwise new work waits until the DM accepts. When the note is missing, unreadable, or in two files,
the offer takes its place and says why it must wait. In a continuing fight, the panel names the fault.
**Resume session** shows its session first. It closes **Templates** and a form without changes. If it
cannot resume, the page says why. The live section follows a renamed heading. When its heading is gone
or repeated, the DM chooses the section again.

The offer ends with **Resume session**, with **End play** or when another session is played. A delete of the
session takes the offer away, and the Undo of the delete puts it back.

The destination of new events is the session in play, else the highest-numbered session of today, else the
newest. When it is not the open note, a line says where events go, with a button that opens that session.
The button gives the same reason as the session picker when a file needs a decision first.

**Messages and tools.** The draft's save state, the **Sections** menu (headed by the word count) and
**Markdown** stand below the editor. The note, **Templates** and the form of a new session share
the window's result line. For a file conflict, missing file or failed save, show a banner below the page
([Keeping a draft](#keeping-a-draft)). **Compare changes** comes first even when Notes is closed.
Show the draft beside the file above the editor. Use Notes when it can show that draft, otherwise
open its Session page. Leave **Resume session** undecided and keep the chosen left panel and Lookup.
Show **Hide comparison** only while the two versions are on screen.
While Splat cannot list the session folder, hide the last scan’s file warnings, links and
choices. Keep the open note, its name above the editor, its caret and the second editor if it was open.
While Campaign locks the session folder, an available link to it says **View session folder settings**.
Only **Edit session folder** puts the keyboard in the field.
When the folder disappears with the note, name the folder to restore. Keep the destination locked and offer
**Copy my draft** and **Try to save again**. Retry and Ctrl+S check the original file before
writing. If a missing draft and its folder need the same repair, give the reason once on Session.
Keep the file path, the effect of saving a new file and any separate write error.
If the file changed, show the two versions for a choice. Only the same campaign
and folder keep their session rows. If the first scan fails, the DM screen and Timeline offer
no sessions from the previous campaign. When the folder becomes readable, return to the active
Scene if its session is available. Otherwise open the usual session. Keep a choice the DM has
already made and leave the Scene for the DM to add.
Show the file warnings that still apply after the next successful scan.
If Splat could not save the default setting before the first scan, show `Session folder not saved`
and retry on the next file check without writing the setting. If a scan finds no sessions but
cannot read every file or subfolder, show `Session list incomplete` in Timeline, Notes and on
the DM screen. Keep any sessions Splat can read available.
When files share a session ID, the banner names the file open in the editor by its path
and offers to make any one a separate session.
Name the file that keeps the recordings, fights and Timeline events beside each choice
and in the result. Keep wrapped help closer to its choice (`XS`) than to the next choice (`S`).
Use paths from the session folder in the choices, result, Undo and deletion question.
If a new copy blocks Undo of a separation, name the files that share the new ID.
Say which file to keep and where to move the others before retrying Undo.
If a Session link in Timeline.md would move an event to another session or lose its session, keep both
files as they are. Name the file to rename. Show which file each affected Session link must name
before the DM tries again. When two sessions would have that link name, give both paths and ask
for a unique name first. Keep links to the other session unchanged. If an Undo still holds the
earlier draft, name the Undo. With duplicate files, move the other copies out of the session
folder for now and press F5 before using the Undo.
Before Undo removes a session ID, check the files and the open drafts. Keep the ID if play, a recording,
a processing job, a scene draft, a tracker change or a Timeline event still needs it. A fight started from
the plan needs that session’s ID until the fight ends, even if the DM pauses during setup. Apply the same
check to Undo of a separation and Undo of the numbered note import. When saved recordings
block Undo, name their session file and the recordings folder for that session.

**Last time.** One line above the draft, beside **Events** where there is room, links the previous session and
shows its recap: the words under **What happened**, else the recap of its newest processed recording, else the
session's Timeline events with their results, else the first written line. **Carry over** adds to the open note what is not there yet:

- the recap, as the embed `![[<note>#What happened]]`. While **What happened** is empty, it is the processed
  recap under a line that says it was written automatically; the embed replaces it later.
- unfinished plan items, with their nested directions. An open scene leaves its completed tasks and
  played fights behind. Count directions left with played fights, including top-level directions.
  Name the fights in the result or by **Last time** when there is nothing to carry.
  In both places, say to copy any words still needed from the named source session.
  The **Last time** link can be hidden while Compare shows that session. When its number
  repeats, include the title. When the title also repeats, include the relative file path.
  If a fight on the same line is still to come, keep the words and remove only the played link’s brackets.
  A pending fight or group can outlive its parent. Its directions follow it.
  A tick on a fight link does not record play. The carried link starts unticked.
  Keep a list item with words outside its links, including directions under a link.
  Keep the link with any open task or pending fight or group under it. Skip empty items
  and references that stand alone after completed work is removed.
- the open threads.

For both the plan and open threads, **Carry over** reads `[ ]`, `[x]` and `[X]` after
a bullet or a numbered list marker such as `1.` or `2)`. Keep the numbering as written.
On an open numbered task that starts with words, keep the checkbox and turn each
played fight link into its displayed words. Other fights on that line stay planned.
Bold marks around a fight link are not opening words. When the task starts with
a played fight and no fight is pending on the line, count directions after the
link and under the item. A link alone needs no notice.

Where there is room, the parts are named beside the button. When a line of the last plan can name a fight, the
button waits until Splat has read the campaign's fights, and says why it waits. It is offered for the current
session and for the newest until a fight is played, a run is open or a recording is live. All parts go in, or
none: a code block that is not closed in the last note stops the act, with the reason. The note's `carried_from`
and `carried_parts` properties record it. For a paused fight or setup, `carried_fights` links the run
to its line in this plan. Reuse the same item if each fight to resume appears once in each plan,
has the same context, has no special mark and has no setup here. Compare the words of each line.
Ignore the bullet, checkbox and spaces at either end. Keep the line as the DM wrote it here.
Otherwise insert the item. Keep separate setups on separate lines. Before offering the action and
again before writing, check both session IDs and all carry properties of the receiving note.
Read the earlier note’s fight links. Its other carry properties matter only when a link needs them.
If a required value is wrong, name the file and leave both notes unchanged. Write the links and
lines in one act. Its Undo removes both and keeps unrelated edits.

When Splat cannot read a plan’s fight links, name the note from the sessions folder and
the property to check. Keep the warning with the Add strip even when **Events** is closed.
Hide the planned fights and their actions in this note. Keep its events, groups, rests and
editor available. Journey checks still work, but cannot add a fight to this plan until its
links can be read. If every link belongs to a different session, warn about a damaged
carry property but keep this note’s own fights available.

**Delete session.** The act is in the session's menu and in its row's menu. One file goes to the Trash at once,
and the result says what stays (its fights and recordings) with an Undo. Splat asks first when several files
share the ID, and names each file, or when the disk has no Trash, because that delete has no Undo. An open
fight, a live recording or a running job blocks it. The files are checked again when the DM confirms.
If deletion stops partway, one warning gives the count, the files left alone and the reason.
Undo restores only the files that went to the Trash.
An unfinished scene stays in the [local drafts](#keeping-a-draft) even when the last copy of the note is
gone. Restore a note with the same session ID to continue the scene, or open **Review draft** to copy or
discard it.

### Notes and templates

A note is a Markdown file. Splat stores what the DM typed, so Obsidian reads the same text. Every place that
edits a note uses the one `NoteEditor` of the kit: sessions, templates, World, Lookup, encounters, groups,
Timeline events and tiles. The views of one draft share its words, its save state and its Undo. Each view keeps
its own caret, folds, find and Source.

**The page is the text.** The Reader draws the note, and a text area takes the place of the block that holds the
caret, with the same type, edge and width. A heading, emphasis, a code span and a link label keep their look
while the DM types. The marks of a list item or a quote stay in their column, and every paragraph of an
item has the indent of its depth. Each source line keeps its place, and one empty line beside a heading is
the space of that heading. The rows keep their heights while the pointer is held, and a selection moves
nothing below it as long as its text fits in the height of its blocks. Code blocks, HTML, managed data and
rules open as source. A block that Splat manages is one muted line (`⋯ Splat data`) until the caret enters it.
An empty note shows its own hint or says `Nothing written yet. Type [[ to link a note, or / for commands.`

**Source.** Ctrl+E switches the focused editor between formatted text and Markdown and keeps the caret, the
selection and the scroll position. Source has no previews; it uses the Reader's type with faint marks.

**The next letter goes in where the DM looks.**

- Session opens with the caret in the note: from the rail, its key, Back, a new start of Splat, **Prep** and
  **End play**. These two give the keyboard back to no field and no card. The note has it, and after **Prep** the
  title of an open form. The left editor of the note keeps it. When the note of another session waits for a choice,
  that note stays open and does not get the keyboard. After the two buttons, Ctrl+Z takes back an act until the
  first edit of the note, also when the note has older edits. Then the edits go first. They also go first after the
  DM opens the note again. **Prep** shows the note also when Templates was open, unless the note is missing.
  The caret stands where the DM left it, and at the end of words that they selected, so the letters replace
  nothing. In a note with no caret yet it stands on the line for its first words: under the first empty heading,
  `Plan for tonight` first, else at the first words or at the end of the note. With that line out of view it stands
  at the first paragraph, item or quote that starts in view, if there is one. It never stands in a heading, a table
  or a callout that the DM did not choose. A callout inside a quote is the exception. Opening the page moves no line
  and writes nothing: the caret stands in the space under the heading, and its line is there from the first letter.
  A field, or a control of the canvas, that had the keyboard gets it back. An open form comes before the note, but
  not when the DM was writing in the note. In the form, the caret stands at the end of the title, and nothing is
  selected.
  No panel beside the note takes the keyboard when the page opens. A dialog in front keeps it, and the note has it
  next. When the campaign has sessions and none is selected, the list has the page to itself and the keyboard.
  Tab, Backspace, Delete and Ctrl+0 act on the note from the start, as in any text; F6 leaves it.
- A press beside a row goes to the row at its height: left of it to its start, right of it to its end, beside a
  table to the nearest cell. That counts in the frame of the editor and in the margin of the page left of it. A press below
  the last line goes to the end of the note. A control that is drawn in the note keeps its own press.
- Formatted text starts below the title lines that the page already shows. The caret stays in the visible text.
  Source shows all lines.
  If the first line matches the title while the DM types, it stays visible until the caret leaves it.
  Undo and Redo keep that line visible in the editor where the DM resumes writing.
  When the DM drags a selection, the editor waits for release before it hides the title.
  A note with no line below its title shows the title.

**Keys.** The caret moves through the note as through one text.

- Up and Down go to the row that is drawn above or below and keep the x of the first key. Page Up and Page Down
  move the caret with the page, at the same height of the window and in its column. The wheel and the scroll bar
  leave the caret. Ctrl+Home, Ctrl+End and Ctrl+A act on all that shows.
- Formatted text has no place in front of the mark of an item: Home, Shift+Home and the arrows stop at its first
  letter. In Source, Home goes in front of the mark.
- Enter in a list or a quote starts the next item with the same marks: the next number, an empty task box. On a
  line with no words it moves the item one level out, or ends the list or the quote and leaves a blank line.
  Shift+Enter is always a plain line break.
- Words typed on the line under a list, a quote or a table are a paragraph: a blank line goes in with the first
  letter. A line that starts as a new item, quote or table row goes on with the block.
- Backspace at the first letter of a block takes the mark of that block, the innermost one first. A heading becomes a
  paragraph. A quote or a callout loses one level on all its lines, and its words stay in place. An item loses the task
  box, then moves one level out, then becomes a paragraph. An item that cannot move out becomes a paragraph where it
  is. When other lines would change with it, nothing changes, and the editor says so. On a later line of a quote,
  Backspace joins the line to the one above. In a panel that shows one part of the note, the heading that makes the part
  keeps its mark. Backspace never takes one letter of a hidden mark.
- After Enter, Tab or Shift+Tab in an item, or Backspace at its first letter, the items of a list have in the file
  the number that the page shows. A list with one other number (`1.` on each line; the rounds 1, 3, 5) is the DM's:
  the keys change no number in it, also when an item moves. When new items fill its gaps, it counts on from then.
  A new list right under words starts at 1, because Markdown needs that. So does a new list whose own number would
  push the lines under an item outside it. When only a later number would do that, the later numbers stay as they
  are. Pasted words keep their own numbers.
- Tab and Shift+Tab in a list item move it one level in or out, with all that it holds. An item that moves out takes
  the next items of its list as its own. When a paragraph would change with it, nothing changes, and the editor says
  so. Elsewhere the two keys move the keyboard on. Escape, then Tab, leaves the note from a list too. Ctrl+] and
  Ctrl+[ also nest. Where Markdown cannot hold an empty item one level in, formatted text draws it there and writes
  it with the first words, typed or pasted. A space before those words changes nothing. The lines after them get the
  same indent. A caret move, a press outside the note, Source and a change of the file put the item back.
- Ctrl+1 to Ctrl+4 make the line of the caret, or each selected line, a heading of that level, in the item or the
  quote that it is in. Ctrl+0 makes it plain words: it takes the innermost mark of a heading, a quote or an item. In a
  selection over several blocks it takes the marks of the headings, and a blank line parts each one from the words
  beside it. The caret and the selection stay at their letters. A task, code, a table and the title of a callout
  cannot be a heading: then nothing changes, and the editor says so.
  In a note tile of the DM screen these keys show the grids, and the menu has the levels.
- The empty line between a table and the paragraph below it stays, because Markdown would read the paragraph as a row.
  Backspace and Delete say so.
- Ctrl+B and Ctrl+I put the style on the selected words or take it away. Without a selection they switch it on for
  the words typed next, over spaces, until the same key, a caret move or Enter. A hint shows the style at the caret
  before the first letter. Pasted words do not take it, and stay out of a style that the DM ended. When the words
  cannot take the style, the editor says so.
- `*`, `_`, `` ` ``, `~`, `[`, `(` and `"` typed over words on one line go around exactly those words, which stay
  selected. They never take the place of the words. A mark over several lines or a hidden comment, or one that would
  change other words, a style or a link, changes nothing, and the editor says why. `[` a second time, with nothing
  between, opens the link picker for them, as Ctrl+K does.
- Ctrl+Z and Ctrl+Shift+Z step through the draft's edits over all blocks. A pause of 1.5 seconds, a space after
  80 bytes, or a paste starts a new step. In a session, an edit in the note and a line added
  through `Draft::insert` both make steps. These include a scene tick and a fight added from the
  picker. Undo in the note also takes away the insertion's result and named Undo. Local Redo
  restores the entry in **Recent actions**. Saving keeps the steps. A separate action that rewrites
  the note ends both Undo and Redo for typing. Examples include moving or removing a plan item,
  adding rewards, updating event links and **Carry over**. A named Undo or Redo that rewrites the note also ends the
  typing history, even for an insertion. Loading another version of the file ends it too.
  Opening another session normally ends the typing history. Splat can keep the draft for a
  live rewards Undo while the session ID is unique, the draft is saved and the file still holds
  the same text. The file can have moved. A reload or discard Undo keeps the previous draft
  even if the file changes while another session is open.

A key that adds, moves or takes away marks acts only when the note then shows the same words, and each block that
the DM did not select keeps its kind, level, parent, number and style. An item that begins a list keeps the number
that it had. Shift+Tab also changes other items: the next ones become children of the item that moves out. Backspace
at a quote changes all blocks in that quote.
`splat_note_editor::reader` owns this rule. When a key would break it, nothing changes, and the editor
says why. The reason names the number when the list would show another one than the DM wrote: `## 3. Vault` below an
item 1.

**Selection and clipboard.** A drag selects over blocks; a second press takes words and a third lines. A drag
scrolls the note at its edge. In formatted text a selection over several blocks changes no block to Markdown: each
stays as the page draws it, with a tint, until the DM types or deletes. It takes both marks of a pair, or neither.
Shift with an arrow goes over a link, a pair of marks or a table row in one step. Copy gives the words as shown,
and Markdown when they are pasted in Splat. Cut gives the Markdown. A copy also has the words that a closed
section or a closed callout hides. A key that would take them away opens it and changes nothing, and the next
press acts. A web address pasted over selected words makes them a link. When it cannot, nothing changes, and the
editor says why. Rich text becomes Markdown where the clipboard offers HTML. Ctrl+Shift+V always pastes plain
words, in place of the selected ones. Outside the editor's menu, a press on a link, a task box or a **Roll**
button acts at its release. A double click that began outside the note, such as on a menu item that opened it,
places no caret in it.

**Menu.** A right click or Shift+F10 opens the one menu of a place: **Edit label**, **Open beside**, **Follow
link**, **Change link** and **Remove link** on a link; **Bold**, **Italic** and **Link** on selected words;
spelling suggestions; the clipboard; **Turn into** plain text or a heading; the table cell's acts.

**Folds.** The arrow after a heading hides its section in this editor only (Ctrl+Shift+[ and Ctrl+Shift+]).
Folds are not saved. The words stay in the note. A caret, an edit, a jump or a find match inside a folded
section opens it; a fold that Find opened closes again.

**Tables.** A press on a cell edits that cell. A right click does too, and opens the menu. Tab goes in reading
order; Up, Down and Enter go by row. Tab in the last cell adds a row and goes to its first cell. Enter in the last
row adds a row and stays in its column. Enter in an empty last row takes it away, and the next words are a paragraph
under the table, in the same quote or item. Each is one Undo step. Below a table that ends the note, Down, Ctrl+End
and a press give an empty line. Down and Up also stop on one between a heading with no words and the next heading.
Such a line is in the file from its first letter. Strips at the edges, a heading's buttons, the
cell menu and Ctrl+Alt with an arrow add rows and columns. The menu deletes them. The header row and one column
always stay. A paste of several lines asks: **Paste as one line** or **Edit table as Markdown**.

**Spelling.** A wavy line in the error colour marks a finished word that can be wrong, in the note that has the
keyboard. A note, a preview or a tile that the DM only reads has no marks. A word that the DM types gets its
mark at the next act that is no letter and no deletion. Only prose is checked. The menu offers corrections and
**Add to campaign words**, which has an Undo. Known words are the names and aliases from World, the names in the
links of the campaign's notes, the party, the campaign and its registered packages, with their plurals and
possessives, and the usual words of the game (DM, NPC, statblock). The campaign's own list is a file ([campaign words](obsidian-file-layouts.md#campaign-words)).
At start Splat takes a dictionary for the computer's languages from the system or its own English ones, else US
English.

**Previews on the Session page.** A line that holds only `![[Note]]` or `![[Note#Heading]]` shows that note or
section in place, read-only, with a link to its source and **Edit link**. Only one level is drawn. A target that
is missing, repeated or unreadable gives a warning in its place, and the Markdown stays. The template's title
and date lines hide above the body; Source shows them. Every other line shows as the DM wrote it, before and
during play: the plan, and a heading with no words below it.

**Images.** An image from the clipboard, a drop or the `/` command goes into the campaign as a file, where
Obsidian keeps the vault's attachments, else beside the note. If another campaign owns that folder, use the
note’s folder. Do not embed an image from the other campaign or remove it on Undo.
PNG, JPEG and WebP are accepted, by content, not
by name. The embeds of one act are one edit. The result's Undo removes the embed and the file while both are as
Splat wrote them. An image that the campaign already holds is embedded with no copy.
The DM can keep working while the files load. A change of page ends an import in that page.
A drop in the same open Notes or Lookup panel can finish after a change of page. Moving Lookup
between its tile and the side panel ends an import in the text. The DM can try again at once. If the note,
words or selection change, or the keyboard leaves the editor, Splat keeps the DM’s work and says
why it skipped the import. A new import can start at a changed selection or in changed words.
While the first import is still valid, it keeps its turn. Splat counts the images it skipped.
For each reason, list the first three file names in order, without folders, and say how many more
images Splat skipped. For two quick pastes, say whether Splat skipped the earlier or later request.
The same rule applies to portraits.
When the editor is gone, the window’s result line names the note. **Recent actions** keeps the warning
for each note until its next import finishes or the DM changes campaigns. If another program takes the file name,
Splat keeps that file. Add the image again to let Splat choose a free name.

**Results.** A link or image that the editor added appears in the window's result line. **Recent
actions** still opens their Undo buttons after the message closes. Refusals and unfinished NPCs
stay with the editor.

**Templates.** The page has a list and an editor. **Sessions**, Escape, Alt+Left, the keys of the left panel and
**Session** in the rail go back to the note. The keyboard goes back to the field or the text that had it there,
else to the open details form, else to the caret in the note. Returning to the same template draft
keeps its caret and scroll position. A built-in template is read-only until **Customize** copies it into the campaign. A
changed built-in offers **Go back to built-in** in place of **Delete**; both have an Undo. **New template** asks
if the template is for a session or for World notes, then for a name or a type. It shows the file's path, and
starts with the title line only. A template for World notes has their type in its properties (`splat_type`). The
list groups session templates first. A session template whose name matches a World type also supplies
new notes of that type. The name field, row and editor say so. Only the default session heading changes to
a World title. If another number field would stay in the note, the World preview says so.
A template shows its fields as
written, and **Insert field** puts one at the caret: `{{title}}`, `{{date}}`, `{{time}}` and `{{campaign}}`. Only
sessions also fill `{{number}}`, so a template for World notes does not offer it. A template with no `splat_type`
and no `{{number}}` is for World notes when it has the name of a World type. A new session offers
session templates. If its last choice is now for World notes only, keep it visible and ask for another
choice before creating the session. Check again at the press. When the choice depends on a custom
World type, keep the fields until Splat has read the campaign’s types. Offer **Try again** if that read
fails. The DM can still choose a numbered session template. An unreadable template names its
file and offers **Try again**. It still takes the place of its built-in. If the Templates folder cannot be
read, name it and wait for a successful read before creating a session or a typed World note.
Show **Try again** in the list’s place, or above the editor or form when it stands alone. Keep the
open template’s words, fields and type. Keep the name on **New template**. Creating or deleting a
template waits for the list. Retrying never submits the form.
If the chosen session folder is unavailable, keep its path and check it again on refresh. World
must not use an older template under `Sessions`. A plain note does not need a template.
If a campaign’s settings file disappears, wait for it to return before using a different folder.
If sync replaces the campaign ID, an explicit **Create** at a free path can still use the starter
sections the open campaign offered. Never borrow the other campaign’s templates. If the preview
offered a template or showed an error, wait for the campaign to return. Later saves still check
who owns the file and keep the draft if that check fails.

### Links in a note

Every `NoteEditor` has the same link picker. It reads the campaign's index of notes and of Timeline events,
never the files, and ranks only the best rows.

- **`[[`** opens the picker at the caret, except in code, HTML, a comment or the front matter. The first of
  the eight rows is the best one, and Enter takes it. `gui::links::offers` makes the rows of every link
  picker.
  - While Splat reads the names, the picker says so, and it fills when they come. When the read failed, it says
    why and offers **Try again**, which Enter does too.
  - Before a letter is typed, the rows are the campaign’s own notes of tonight: the links of this text (`[[…]]`
    and Markdown links to a file), the nearest before the caret first, then the links of the session’s note, then
    the notes opened last.
  - Typed words find names and aliases: the whole name, its start, the start of a later word, then a part of a
    word. The shorter name comes first, then a World note, then a note of tonight. The campaign’s own notes,
    creatures, sessions, encounters and Timeline events come before the books, under `Rules`. Only a whole
    name of a rule comes before them. Rows that would look the same say first what differs: the words of a
    rule, the file of another entry, or the number of the event on the Timeline.
  - When names leave room, notes that match by a heading or their text follow. The label says what stands
    below it: `Rules`, `Other matches`, or `Rules and other matches`. A list with only books has no label. When
    no name has the words, **Create** is active.
- A row is a file, so two notes with one name are two rows. Each says what it is (`NPC`, `Creature`), and a
  plain note names its folder. A World note has the icon of its type, an event the one of the Timeline and a canvas the
  one of World. A link that Obsidian cannot follow says `Splat only` on its row. An alias shows after the name and stays
  as the label. A link to an event is `[[Timeline#^<id>|<name>]]`, and a link to a canvas `[[<name>.canvas|<name>]]`.
- After **`#`** the picker lists the headings and block IDs of the note named before it, or of this note. A
  repeated heading is listed once, because a link finds the first.
- **Create** makes a plain note. **Create NPC** and **Create location** make that type in one step and set no
  place. **Create by type…** asks for a World type, with the name, the place, the path and the template in view.
  Its first type is active. Splat writes the link first and then the file. When the file cannot be made, the
  words come back and the picker says why.
- **`/`** at the start of a word lists the commands. **Link a note** is first and is active from the start. On a line
  of its own the blocks come next: headings, lists, a quote, a table (`3 × 3 · Try /4x3`), the callouts and a line, each with its
  Markdown beside it. Below them are the new notes, **Generate NPC** and an image from a file. The hints stand in one
  column. A cut hint opens outside the picker when space permits, and the letters after `/` narrow the list. An unfinished name stays with its
  command, also after a restart. The drafts menu in the rail opens it at its place, or shows it for a copy
  when that place is gone.
- **Ctrl+K** makes the selected words on one line the label of a link. In a link it opens **Choose existing**,
  which changes the target and keeps the label. Elsewhere it opens Lookup.
- **Ctrl+Shift+K** and `Look up “<words>”` in the menu search Lookup for the selected words, in a note and in a
  reader. In the picker of selected words, a second Ctrl+K searches Lookup for the words of its field.
- **Generate NPC** rolls a character in a card. Its parts can be rolled again or typed. **Save NPC** makes
  the note and the link. Above the fields, name each campaign table. If one failed, show its file, the
  fault, the substitute and **Open note**. Opening the file in Lookup sets the card aside. Each reroll
  changes only the sources of the parts rolled. Keep these with the roll through **Resume NPC** and
  **Undo reroll** until the campaign closes.
  Show **Enter** while the note has the keyboard and **Ctrl+S** when the card
  has it. Enter also saves in the name field. Escape hides the card, and a line below the note offers
  **Resume NPC**, also after a restart. **Discard** has an Undo.

A press on a link in a drawn block follows it. In the open block, Ctrl+Enter follows the link at the caret.
A web address in plain words is a link as it stands. Its menu has only **Follow link**.
Ctrl+press opens a link beside, in a drawn block and in the open one. A link to nothing opens the picker instead.

Each note or image that a pick made offers `Undo add “<name>”`. It removes the file
and puts the words back only while the original link or embed and the file are as Splat wrote them.
Cutting through the insertion or replacing it ends this Undo, even if the same words stand there again.
Keep both the file and the DM’s words and say what changed. When the DM leaves a World note, Ctrl+Z
uses the same insertion in its saved draft. If that history is gone, keep both and say why.
When Ctrl+Z took the link out, Redo of that step protects the restored link and its file. The line says
`“<name>” is still in the World.` and its Undo
removes the file. This ends Redo if it could restore that insertion. A separate Redo after new typing stays.
Undo and Redo of the typing cannot bring back a link to a file that this Undo removed.

`NoteHandle::insert_link` is the one way to put a link in a note from elsewhere: over the selected words, at the
caret, or at the end of what the editor shows.

### The session's plan

The note is the plan, and shows it whole. One function finds the plan section, for each reader and writer
(`sessions::plan_section`). It is **Plan for tonight**, at any heading level. Without that heading it is the first
heading whose whole text is one of these, in any case: Plan, The plan, Tonight, Tonight’s plan, Plan for the
session, Session plan, Prep, Session prep, Preparation, Scenes. A level 1 heading is a title and does not count.
A heading inside Recap, Recap of last time, Secrets and clues, What happened, Open threads, Next time or
Loot and rewards does not count. The plan ends at the next heading of its own level or higher, or when
one of these sections starts at any level. Only a link in the plan section plans a fight or group.

Splat adds its lines at the end of the plan section, and refuses when the note would not show them. When the note
has none, the act adds `## Plan for tonight` at the end of the note, and its result says so. The empty **Events**
names the most used headings.

**Scenes** are task lines of the note. The DM ticks, changes, orders and removes them in the note. A done task
that links a World entry has **Add to Log** one `S` after its words or beside the first line if the words wrap.
Opening a short task for editing leaves the action in place. As the DM types, the action follows the words.
**Add to Log** opens that entry's Log field with the scene's words and the names that they link, and asks which entry
when there are several.
List each entry once, in link order. Put the scene’s link text before the entry name when
they differ. Include the file path for entries with the same name. A name that only opens
the line (`[[Rowan]]: …`) stays out. The stamp is the session of that note, so a note
whose file is gone has no **Add to Log**. A task to do keeps the room for it, so a tick moves no words. A linked
creature or NPC opens in Lookup, which has **Start fight** as a button or in `⋯`.

**Events** holds what the note cannot show in a line: first the session's Timeline events in story order, then
the fights, groups and rests of the plan section in the order of the note. One heading with a count opens and closes
it (Ctrl+Shift+E). Closed, it keeps the Add strip above the draft, at the same place. An add that only writes a line
of the note leaves it closed; a scene, an event and a rest of the party in play need a field, a row or a result, and open it. Open, it has its own column, a reader's measure wide, when that much is free beside the draft. Else
the Add strip stays above the draft, and the rows and the note are one page with one scroll.

**The page moves only when the DM moves it.** When something above the text gets taller or smaller, such as a row
that comes or an open row that closes, one line keeps its place on screen: the caret's line while the DM types,
else the first line in view while the DM reads in the note. With the plan in view, the top of the page stays. When
the page is too short for that, it gets empty room until the keyboard leaves the note. A row that the DM adds or
opens comes into view. Ctrl+Home goes to the first line of the note, with what stands above it when both fit, and
Page Up goes on over the rows.

When a row starts at the draft, align its first words or mark with the note text. This includes the
**Events** caret, **Carry over** on its own line, **Add** (and **Fight** when it starts a new line) and the save mark.

**Add strip.** **Fight** and **Group** list what the campaign has, with a new one first and a field that finds or names one. The second line of a
row says whether the plan has it, its difficulty and its creatures. An encounter with unsaved changes says **Draft**
and gives the facts of the draft, as its row in the plan does. Two files with one name show the end of their folders
first. Use the available height and up to a list’s width. Show the full name and details
of the active choice. In **Fight** offer **Create encounter** only when the name is free.
Two copies of a fight or group with one ID still hold their names. When the DM picks either,
name both files and ask the DM to compare them and move the extra copy outside the campaign. Explain a name conflict with
a group even when the list has partial matches. **Create encounter** makes an encounter
with only the party and adds its row,
and the DM stays in the plan. Its first Undo takes out the row, and the next one the file. Redo puts them back in
turn, and refuses with the name of the file when another one has the encounter's ID by then.
In **Group**, show the exact name on **Create group**, including the number added to a
taken name. A group needs a creature, so it opens in
Encounters with that name and the keyboard in the search, and its first save adds it to the plan.
**Scene** opens a form under the Add strip, up to one reading measure wide. Give the title the
larger share of the row so the DM can see more of a long title. **Add** stays one `S` after
**Link a note**. Both move below the scene field when the line is too short. **Close** and the reason
to wait stand below the fields. Enter writes `- [ ] <words>` in the plan section.
Join pasted lines with a space and keep spaces within each line. A link can need two adjacent
spaces to name the right file. In **Link a note**, explain a taken name in place of **Create**.
If the file arrives after the search, keep the search open with its words and the reason.
The note shows that line while the keyboard stays in the field for the next scene.
Unfinished words stay with their session. Undo of a note created here takes back its link
while the scene is unchanged. If an unfinished scene still needs the note, name the scene
and its session and tell the DM to remove the link in **Scene** before retrying Undo.
If Undo removes the new file after Undo of **Add**, neither the note editor nor the session
history can restore the broken link. Keep the submitted words for the DM to copy and repair.
**Rest** asks when the rest is: **Later** adds a task to the plan, which is also a row of **Events** until it is ticked,
**Already taken** adds an event to the Timeline, and **Now** rests the party in play. The heading of **Now** says
where that rest goes (`party_rest_goes`). **More to add** offers **Start Day N**, Travel or a Major event on the
Timeline.

**Rows.** A row has an icon, its name, one main action and a menu. Keep that action
and the menu beside the name with `kit::list::with_actions`, even in a wide pane.
The rule below the row spans the pane. The second line gives the day, then the
facts, then the state. One row is open at a time. When both parts have rows, a quiet label heads each:
`On the Timeline` and `In the plan`.

- **Fight.** The row shows the roster and the [difficulty](#the-encounter-ledger-and-editor). **Start fight** is primary on the first
  planned fight. A saved fight offers **Resume fight**; **Start another fight** and **Delete the saved fight** are
  in the menu. If several files have the same fight ID, keep Delete disabled and list the files there.
  Number repeated fights in plan order on both **Events** and the DM screen.
  **Setup** and **Resume fight** stay with the chosen line until the fight has an event. Then the event
  offers the way back. **Start another fight** on that row also completes the row at round one.
  If saving a draft stops a planned start at a conflict, resolving it leaves the editor open.
  Show how to return to **Session** in place of starting from the editor. **Back to session**
  opens **Events** and focuses the same line’s action. Show the ring on that action even after a click.
  Do the same when a travel check sends the DM to a fight or group. If the line changed, ask the DM to
  choose again. If changed fight links block a start during a session note conflict, name the
  file and direct the DM to resolve the conflict in **Session**.
  A fight started without choosing a line uses the first line for its encounter that has no setup.
  Use that line for its travel day and for completion. In setup, show the day beside the session.
  In **Events**, on the DM screen and in setup, show the time of a check made during the day,
  such as `Day 1, 08:00`. Keep the number of the fight in plan order.
  Before the first day, show the time since departure. Include the journey name on hover and
  in speech. Check the plan again at the start of round one. If every line has a setup, take no day
  and complete no line. Keep that decision at round one. Deleting an older setup or
  moving a line cannot transfer a completed fight to a different line. Undo of round one releases
  the automatic choice. Redo restores it. Other lines keep their own actions.
  Ignore ticks in the line and its directions. Edits keep a fight that appears just once in the
  whole plan and has no travel mark or block ID. A repeated fight needs the same line, even if
  only one is left to play. Another line keeps its roster and **Start fight**.
  When a play no longer matches its line and that encounter still has a free line, name it in
  **Events** and on the DM screen. Ask the DM to check the plan before **Carry over** and
  in the result. A changed line and a removed one can look the same. Say the DM can
  continue if each open line is still planned. Leave the choice of line to the DM.
  Each **Carry over** keeps **Resume fight** on the matching or newly inserted link. A completed parent,
  a heading or a played fight on the same line can drop out. The other links keep their
  own state. Playing the copied fight takes only its line, even after another carry.
  Check the line in the new session before using a travel day. Say when its journey is in
  an earlier session, the chosen line is gone or unreadable links hide the check. Name a
  previous event only if the session has one.
  Starting in a different session without carrying the plan takes neither session’s line.
  A continuation can use an exact match in that session only if the line has no setup of its own.
  The fallback for a single edited line applies only within the plan that chose the fight.
  An open row lists the members. An encounter with only its party says `No creatures yet.` and has
  **Edit** in place of **Start fight**, which is then in its menu.
- **Played fight.** The row shows the outcome and the last round. If there is no outcome, keep **Ended**
  beside the round here and on the DM screen, even with **Continue fight**. On opening, show the party's HP, the log, where
  it was, and links to the whole run and the Timeline. Before asking which session to use
  for an unfinished run, check that the fight can resume.
- **Group.** **Add to fight…** and **Edit**. **Edit** opens the group in Encounters, as the one of a fight does.
- **Planned rest.** An open task `Short rest` or `Long rest` of the plan. It has an order, and no action of its own:
  the rest of the party ticks it.
- **Other events.** The title and the notes. A journey also has its [encounter checks](#timeline).

**World changes** folds the Log lines that this session gave to World entries, each with a link to its owner.

A fight or a group is a link to its file in a list line of the note. The row shows the file's current name. A
link that names several files lists them and the DM opens the right one.

**Order.** Alt+Up and Alt+Down, the menu, or a drag moves a row within its part. Back from the editor of a fight or a group, the keyboard is on its row while **Events** is open. A row alone in its part starts no drag. An event moves in the Timeline.
A fight or group moves with all its nested lines, and no other byte changes. **Remove from plan** takes out
the link, and keeps the words around it and below it. **Delete event** deletes the event from the Timeline.

**Rewards.** A played fight offers **Add rewards**, with an **Include XP** choice, on its row, in the run and in
History. For a fight that spans sessions, the menu keeps the chosen session in view. If another
linked session already has the rewards, link to its note by name and change **Add rewards** to
**Add another copy**. Say when both sessions will count the XP. Check the linked notes again
on the press. If the awards changed, stop and let the DM check them. Undo of a copy leaves
the other notes alone.

The result and Undo name the fight and the destination. Splat writes one block under **Loot and rewards**
with the fight, the XP and the loot. Then the row says `In notes`, also after a restart,
because Splat reads it from the note. The result counts loot lines marked as not rolled and
awards that are not known. **Events** shows the session's XP so far. A run that Splat cannot
read blocks the act. When the open fight row reports a file error, block **Include XP**
and the button to add rewards. Give **F5** to reload the saved fights in both hints.

**Results.** Each plan action names the item in the window's result and in its Undo. An act on
the note reads the file first, saves the DM's words, and changes one fragment. The latest act has the
button. The keys reach earlier acts on the same note. Undo and Redo keep later edits to other rows.
When a line changed since the row was drawn, the act changes nothing and says so.

### Party bar

During play the party bar stands below the Session page. It shows each member's portrait, first name, HP with
its bar, temporary HP, HP state, and then passive Perception, AC, Insight and spell save DC. It has no title.

All members show the same parts. When they do not fit, `party_bar::fit` answers which parts go: DC, Insight, the portraits, AC, the words of the HP state (its icon stays) and of
temporary HP (`+5`), the whole first names (`Bra.`), and passive Perception last. HP always stays, and so does
temporary HP in the bar. No member is cut off: `N more` opens a menu of the others with their HP. Two members with
one first name get as much of the surname as tells them apart.

Hover or the keyboard shows a member's full facts: where the HP comes from (the open fight, an earlier fight,
the long rest, the sheet), the scores, the conditions, and when the sheet was last read. A press opens the
member on [Party](#party). The source of the numbers stands before **Hide the party** in full words, in short
words, or not at all, as the room allows; it takes no room from a member.

### Timeline

The Timeline is one file, `Timeline.md`, with all events in story order. The page shows them as a list with a
spine. A press on an event opens its form beside the list; in a narrow window the form takes the place of the
list and **Events** goes back.

**Reading the story.** A day heads its events with its number, title and session. A row repeats the day and
session when they change. A line above the list says the day and session of the row at the top, once the list
has scrolled. A row shows the same words at each place on screen, so nothing comes or goes during a scroll. A
major event or fight shows the opening line of its notes under its title. A search shows the line it found,
including the day of a matching journey check. Keep the day and match together, even beside Lookup.
Use the remaining room for whole words on each side. Show more of the line as the row grows. If only the day matches, give a linked check the
same short preview as an opening line.
Links in the notes and places with a World note open in Lookup. Put the place on the next line when it
does not fit beside the title. Travel and rests otherwise take one quiet line. A long
rest shows **Full starting HP** only when it counts. Show due day marks under their day or the journey or rest
that crossed it. Show the next mark at the end. A press opens Trackers at the notice or the upcoming mark.

**Header and filters.** The header gives the count and the campaign's clock (`Now: Day 2, 14:00`). Below stand a
filter by kind, a search that fills the space and a filter that shows the short session name, always on one line.
Where the search has less than 160 px, the kinds become one menu button. With no event open, the list and
filters fill the page up to its right gutter, including beside Lookup. This gives long matches more room.
The menu follows the event's words. The rest of the row still opens the event. When details open and
the previews wrap, keep the chosen row at the same height on screen. Move it up only as far as needed
to show the whole row.
Beside its title, a row shows each fact whole or not at all. A warning has its own line below the title. It
comes and goes when the DM leaves `How long`, and never between a press and its release. So the rows below stay
in place as the DM types, and a press meets the row under it. If the row was fully visible, keep it
whole when the warning appears, even when the press opens another event.
Use `No session` in both the filter and the event. Explain on the empty page that days count story time.
The search reads titles, places, notes, results and checks. The Timeline prepares its index in the background
when the page opens. While that work is in progress, a search shows `Searching events…` and keeps the total
in the header. Keep the keyboard on the list while it updates. A move follows the same event and a deletion
chooses the next match, or the previous match at the end. `day 3` finds events that start on Day 3
and journeys with a saved check on Day 3. Only checks on that day can supply words of a dated search.
List the journey once. Show the day beside the matching check and open the form at that check.
Keep a new event or one opened from another page visible until a filter changes.
The count of events outside the filters stands in the header, so the fields stay in place as the DM types.

**Adding.** Each kind has its own add button: day, travel, fight, short rest, long rest and major event.
A double click on one adds one event.
Where they do not fit on one line with **Add to**, the day keeps its button and **Add event** has the others in a menu.
While the file waits for a choice or a repair, each way to add an event says so and adds nothing.
**Record fight** only writes the event; fights are planned in Sessions. **Add to** names the session that takes
new events. Keep the title beside a repeated number in **Add to**, **Use**, the closed filter and
the event list. Give the session choice up to half the line and wrap long names.
A session filter sets this destination until the filter clears. A choice in **Add to** lasts until
the DM leaves Timeline. Play stays in its own session.
When there are no choices, **Add to** and the **Session** field of an unassigned event say
`No sessions yet`. If Splat cannot list the folder, both show the sidebar’s folder warning
until the next good read. Check for a missing folder even between scans. While the folder is
missing, omit **New session** here and show the same warning on a journey check
that needs a session. If the folder exists but its list is incomplete or unreadable,
keep the warning and the route to a new draft.

To insert an event, point at the spine between two rows, use **Add event after…** in the row menu or press
Ctrl+Enter. Keep the plus to the left of the icons. Draw a line to the end of the longer row. A drag of more
than 4 px shows the same line. Scroll at the edges and cancel on Escape. Insert immediately after the row, even when
the next event is hidden. Check that the same two events still surround the gap in the file. The session
filter comes first, then the row’s session, then **Add to** for a toolbar entry. Show the destination in
the menu. A moved event keeps its session. Keep the list in place when the new row fits. A new event opens
at its title. Undo of an insertion keeps another selection. If the inserted row was open or active,
the next visible row or the last one left takes the keyboard.
Enter in Title, How long or Where takes the keyboard to the open row, or to the
event menu when the list is hidden. Choosing a place returns the keyboard to Where.

**The form.** Title, kind, length, start and end, notes, place, session, and the event that it comes after.
When Notes share the column with the other fields, let a long note use the height left over after the
other fields. Days number themselves. **How long** accepts figures, number words (one through twelve, fifteen, twenty,
thirty, forty, fifty, sixty and ninety), halves and short units (`3h`, `2 hr`, `90 min`, `1d`).
Add parts with their own units in any order, separated by spaces, a comma or *and*.
Ignore an opening *about*, *around*, *roughly* or `~`. *Overnight* and *all night* count as eight hours.
Keep the words as typed. Show the counted length below the field, including in the session plan’s travel checks.
If any part is unclear, count none of it and warn even before the first day.
Where shows a link to an exact World place or offers similar names. Both use the end of the field
so Where and Notes stay in place as the DM types. When the place wraps in a fully visible
event row, keep its time warning in view. A long rest asks if it counts for starting HP in its session.
A fight that went on over several sessions names each.
A fight shows its result under the title. **Open the log** leads to the live fight. For a paused or
ended fight it shows the saved log here without resuming play. If the list has no save or several
saves for the fight, keep the recorded result and omit the log. Here and in **Session**, show an
error if Splat cannot read the file. Warn if the file changed and Splat can still read it.
In both places, name F5 when the DM needs to reload the saved fights.
**Add long rest after this fight** stands on its own line. Notes that mention the event and fields in
the file that Splat does not know come last.

**The first event.** An empty timeline has `Start Day 1` and `Other event ▾`, a menu with the other kinds.

**Clock.** Each event starts when the one before it ends. A day heading gives the day only. The header,
list, form and **Events** show a time of day once a length gives one. **Start Day N** names the day at the end of
the chosen session. When a length ends at midnight, the heading marks that day. Press again to start the next
one. If events precede the first day, offer one repair above the list. With events and no day, ask once
where Day 1 starts, **Before the first event** by default or **Here**. **Here** means after the chosen
row, or after the last event from the toolbar or the plan. Check the chosen gap against the order
when the menu opened. Day numbers in the
file that differ from the clock have a warning on each row and one message for the file.

**Encounter checks.** A journey rolls for encounters on a table that a World note marks with **Add to roll
tables**. In the form, show the checks just below the clock. Bring them into view when the DM chooses a table.
Use the same searchable picker for **Table for new rolls** here and in **Events**. Show the file and
key for tables with the same heading. Keep the difference between keys visible even when it falls
in the middle. Put the file and key below the heading until there is room for the full form.
Keep the chosen key when a heading changes. If a table goes missing, name its saved key by the picker.
Explain how to restore it in World or choose a table for future rolls. If the DM chooses **No checks** while there are results,
ask them to clear the results first. Let the dice and interval wrap below the chosen table.
Keep the dot before the dice only when they fit beside the table.
Put **Roll all** or **Roll empty rows** after the table and dice, before the individual checks.
Tab from the table reaches it first. Size it to its words. Explain that earlier rolls stay only once there is a roll.
While several checks await a result, keep the button in place. Disable it when no field is empty.
When one check remains, let the advice about earlier rolls take the button’s place.
A short result keeps the next field still. Longer words and Plan choices can move it down.
**Events** and **Timeline** share the pending entries for each journey. Keep them when the DM visits
another journey. A change of table clears that journey’s entries. Closing the campaign clears them all.
Skip every field that contains text, even an invalid number. A saved check replaces its entry.
Clearing it opens an empty field. Show a refused roll with its reason until the field changes.
Editing, rolling, clearing or undoing another check leaves the reason in place.
Keep a result and its **Clear** button within one reading measure.
The form and the **Events** row show each check on one line when it fits. Wrap the controls below
the day when space is short. Keep the input in place when **Roll** becomes **Use roll**.
Before the first day, use
`At departure` or `After 8 hours`. Once the clock starts, use `Day 3` or `Day 3, 08:00`. The DM rolls it,
types a roll, or rolls all empty lines. A result that links an encounter or a group offers **Plan “<name>”**,
which adds it to the plan of the journey's session. Show the first three choices beside the check and
keep the rest under **More**, including those already in the plan. If more than one file matches a link,
show the link name on the menu button. Keep **Choose a file for “<name>”** in the hint, the spoken
name and the heading above the paths. In **More**, separate the next Plan action from those paths
with a rule. When a check offers several fights, name each one already in the plan.
Check the file and its ID again on the press. Keep the original
travel check on the link to that file. Each check can have one pending line for that fight.
A group has one row. Add a fight before the first one still to come, ahead of its whole scene when nested.
Keep a blank line between the new item and a following paragraph so the paragraph stays separate.
In **Events**, keep the journey open and give the new row's main action the keyboard.
Splat only plans or starts a fight when the DM asks. After a change of the length, a result with no line
stays under `Outside this journey now` until the DM clears it. Split a journey with more than 31 checks.

After a table change, keep the time on earlier checks between the new intervals. Use the row’s
day, time or hours since departure in the spoken names of **Plan** and **Clear**.
Name the journey and its event number in each result and Undo. For a single roll, **Plan** or
**Clear**, give the check’s day and time or the hours since departure. For several rolls,
keep the count and give the start of the journey. Use the row’s interval for the Plan result,
including a watch at midnight. When the table is unknown, keep daily labels for whole days.
Name the table when it changes.

**Order and delete.** **Move up** and **Move down** (Alt+Up, Alt+Down) or **Place after** change the
order. While filters hide the next event, the act waits and says so. Show the reason for a blocked
move at the right end of the active row. Text that the DM indented below an event in
`Timeline.md` moves with it. A delete takes this text too, and its result says so:
`The text below it in Timeline.md went with it.` Undo brings both back. A delete keeps a link in the notes and
lists the notes that link the event. Each act on an event has one result with an Undo. It acts only while the
event, or for a move the order, is as the act left it. Apply these rules to the event’s words.

- The words typed in a new event belong to its add, until another act with an Undo starts. One Ctrl+Z takes the event with
  its words, and Redo brings both back. Each add remembers its own words. If another event is open or
  the plan row is closed, the key names the action first. When Timeline has no open event, Redo can
  reopen the event in one press. If Redo fails after the DM typed in the event, keep the removed event for **Copy text** and
  retry with its original ID, place and session checks.
- Redo of a deletion names the event before taking its words again unless its form or plan row is open.
- A rename with F2 or **Rename…** is one act. Its Undo needs only the title to be as the rename left it, and keeps
  the other words.

**Rename.** After a new title, the form offers to update links that show the old label. A link to a day
with the right title but a different day number gets the same offer, even after a restart. Links with the
DM’s own words stay as written.

**The file.** The page saves by itself ([Keeping a draft](#keeping-a-draft)). An edited field keeps its
indent. A new field takes the indent of the first field, or two spaces on an event with no fields.
Indented text below an event belongs to it, even after a blank line. Text at the start of a line stays
between the events. Four spaces below Notes, Place, Length or Result add words to that field. A Result
with such text no longer follows the rounds of its fight. A block of code goes into the field whole or
stays below it whole. Code in a field keeps its indent and empty lines, even while it has no end mark.
While the DM types the code, stop at the end of the Markdown block. Leave separate text below it alone.

Before saving, read the file back with the session links resolved. An unchanged Session link with
no saved ID can find a new session or become unresolved when its session is deleted. Keep the link
and flag it while the session is missing. Name the unresolved link and say that no session is linked.
Change the owner in memory only after the write succeeds. Undo and Redo of an edit that kept
the same handwritten link keep its latest reading, even if its session is gone. When Undo restores
a link that the edit or deletion removed, check the restored line on the next save.
If the session is missing, give its name and file relative to the session folder as they were
when the link was removed. Offer **Copy session ID** for each missing link. Number the files
and buttons in the same order when several are missing. After a deletion, also offer
**Restore without missing links** to bring back the words and the links that still work.
Stop if a file rename would break a link or if the link would switch to another session.
Also stop if the words or the lines that belong to a field would change.
Keep the draft and start the next edit from the last words that read back. Name the event and the
cause. If code marks or a different indent hide the Session line, name the marks or the indent.

Two lines of Notes or of a result read as one field. For a field with one value the
last line counts, and an earlier one is text of the DM. After a clear the last line stays with no value, so the
earlier value does not come back. A file that changed on disk under unsaved events is a conflict, also when
another event changed: Splat merges nothing, and the DM chooses the disk version or their own. **Overwrite with
my draft** asks first. A file that does not parse names its line and blocks the acts that would write it.
For an unsupported version, give the value on disk, the expected value and the line when known.
Offer **Edit in Obsidian** and **Show file** when Splat read the file but could not parse it.
If the file still cannot be read after a restart, the rail opens the saved draft for reading and
**Copy my draft** copies the whole Timeline. Answer Ctrl+N in the file warning while the draft
waits. Clear that answer after a repair. **Try again** returns to the choice of
versions if they still differ. If the file is gone, offer **Save this timeline there again** and
let the DM copy unsaved events. If that save fails, show the reason in the same warning. Name the
session folder to restore when it is missing.

### Notes panel

With no campaign open, Ctrl+J opens the panel on the same page. It says `Notes belong to a campaign.` and
offers the list of campaigns, or `Create campaign…`, which opens the start page. On the Session page, which says
so itself, the key opens the list.

Ctrl+J opens the notes of the session in play beside any page, at **What happened**, and puts the caret there.
On the DM screen it writes in the [What happened tile](#section-tile) when the grid has one.
The panel shows the note from that heading to its end; it is a view of the same draft as on the Session page.
Press empty space on the page to type or paste in the open panel. A shortcut that leaves the keyboard
there keeps that choice. Ctrl+S then saves the note. Pressing a control or selectable text, changing pages
or moving the keyboard away ends the choice. On the Session page, Ctrl+J goes to that section in the draft,
and Alt+Left goes back. When the panel closes, the keyboard goes back to the field or the text that the DM left.

Its title line has the note's name, date and **Close**. The save state, **Sections** and **Markdown** stand at its
foot. When no session is current, the panel offers **Resume session**
after a restart during play, else it says how to choose one.
When there is no session to show, use the same words as the play bar beside **New session**.
While a form on the Session page has unsaved fields, the panel waits and says why.

## The DM screen

The DM screen shows **tiles** on a **grid**. It is a ledger's spread, not a dashboard.
A tile has no card, no fill and no radius in play: a `Group` title over a hairline, and its content on the page
surface. A kind, a heading and an entry have one title style. Room and hairlines separate tiles.

The grid stands in each state of play, and no tile moves when play starts. The **play bar** over it names the
one session that every tile reads:

| State | Play bar | Tiles |
| --- | --- | --- |
| In play | **Prep**, the session, a paused fight, **End play** | Read and write its note |
| Not in play: the session whose play waits after a restart, else the one of today, else the newest | The same acts, with `Last played` or the session's word and date, then **Play session**, or **End play** and **Resume session**, and a `⋯` menu | Read its note. Enter in a section and a press on a task say why they do not write |
| No session | `No session yet`, a paused fight, **New session** | The session tiles say `No session yet`. The others work. A new campaign shows [the first steps](#the-first-steps) in place of the grid |

- If Splat cannot list the session folder, the bar and session tiles show the sidebar’s folder
  warning in place of `No session yet`. Keep the same actions.
- `⋯` has **New session…**. While the play of one session waits, it also has **Play “…” instead** for the session
  of today or the newest.
- The bar is one line in each state, so the name of the session gives way and shows whole on hover.
  For a session without a date, leave out the date and its separator.
  Under 1,000 px of page width, `⋯` also has the paused fight and the **End play** of a session that
  waits. Show **Paused N** beside the dots while the menu holds paused fights.
  In play it shows only while it has one of these. Under 640 px, beside a panel, leave out the date
  and the icons on Prep and Play or Resume to keep more of the session name visible. The section of
  play stands in the [Current section tile](#current-section-tile), not in the bar.
- When play cannot start, a line under the bar says why, with **Open Session**. When two files claim the session,
  it names both. When a file goes away, the tiles and Notes keep using that session's open draft.
  Without a draft the tiles have no words.
- A note that waits for the DM's choice (its file changed or moved, or cannot be written) stops only what writes in
  that file. Play, a fight and a recording start and end. The tiles show and change the draft, also when they tick
  a task. The message at the foot of each page has the choices. An act of Splat on the note, such as the tick of a
  rest or rewards, says that it was not made, with the name of the note.
- A section that the DM takes before play is a look: play starts with it. The Undo of **End play** goes back to the
  section where play ended.
- **Open note**, **Open Session** and the plan go to the session in the bar, in place of what the Session page
  showed. A form with words stays a draft. While another note waits for a choice, **Open note** says so and stays.
  When the note and its draft are both missing, **Open Session** appears under the bar.
  During play it moves to Notes while that panel is open. While **Resume session** waits after a
  restart, it stays under the bar. Both routes go to the missing session. A single message names
  the session and folder, offers **Open folder** and **Back to DM screen**, and says how to refresh.
  During play, the **Notes** hint and Ctrl+J on that page give the same repair.
- The Fights tile, the bar, `⋯` and **Start fight** in Lookup start a fight by one act (`screen::start_fight`)
  unless the [session choice](#preparing-a-session) comes first. Before
  play it takes the session of the bar in play, at the section on the screen, and the page of the fight says
  `Play of “…” started.` Splat reads the folder again at the press, and **Continue fight** asks the Timeline.
  When play or the fight cannot start, or the fight stays ended, nothing changes, and the result says why.
- During play the bar offers only a paused fight that started or went on in that session. Older ones stay in Encounters. Before play it
  offers each one. `Resume fight · <name>` is for one. `Paused fights N` is a menu with the name, the round and
  the time of each, and `⋯` has a line for each. In both menus, distinguish equal names by their plan
  number and session when known. Group the numbered setups of one encounter in one session
  at its most recent setup and show them in plan order. Show the save path for names that still match.
  Resume runs the same checks as the plan and says why it refuses.
  While Undo removes the session ID, the button and menu item give the same reason as the bar.
  Check again on the press.
- A file that Splat cannot read shows its fault under the bar, in the place of the grid.
- **Play session** on the Session page opens the DM screen. A fight or a recording that starts on another page
  starts play too.

### The first steps

A campaign with no session shows one empty state in place of the grid and the play bar (`screen/start.rs`):
`“X” is ready`, what the DM screen is for, and three steps: `Add the party`, `Build an encounter` and `New
session…`. Splat reads each step from the campaign and keeps no state for it. A step that is done has a tick and
says what the campaign has (`4 characters`), and its button still works. The first step that is not done is the
primary button and has the keyboard. The page has the steps while the campaign has no session, so they come back
when the DM deletes the only one. When the session folder has notes from before Splat, `Use old sessions` stands in
place of `New session…` and opens the Session page ([Notes from before Splat](#notes-from-before-splat)).

The grid shows without a session when the DM uses it already: the campaign has a fight or an event in the
Timeline, or the DM arranged the tiles or pinned one. `Show the tiles` under the steps keeps the built-in tiles as
the DM's own (`DM screen.json`), with Undo. A fault keeps the grid too: Splat shows the steps only when it read the
fights, the sessions, the Timeline and the layout (`start::first`). A fault in `DM screen.json` shows its message
there. While the first read runs, the page is empty. `Pin to DM screen…` shows the grid for the choice of a place.

### Grids

- A grid has 12 columns with `L` between tiles. Its rows share one **row height** from 48 to 400 px in steps of
  4. A tile has a column, a row and a span of whole cells (`screen::Place`), and
  no two tiles of a grid share a cell.
- A tile is as tall as its rows and the gaps between them. It never grows with its content: its body scrolls
  inside it. A tile one short row high borrows from the gap under it for one whole `Read` control.
- **Compact grid.** The columns share the width down to 720 px (`MIN_GRID_WIDTH`). Below that, for example beside
  a panel, Play shows the tiles in one column in reading order, each with the width of the page and its own
  height (`stacks`). The page scrolls only down. A drag of a pin then offers a tab on each tile; the map has the
  other places. Arrange keeps the 12 columns and scrolls in both directions, because it shows where the tiles
  are. The play bar, warnings and grid controls stay outside the scroll.
- Each grid keeps its own position, and `Done` gives back the one from before Arrange. That position moves only
  when it shows no part of the tile that had the keyboard last, or not the title of one that Arrange added.
  Bring a tile into view when it gets the keyboard, when the DM adds it, and after a move or resize by key.
- **A new width.** The window or a side panel can change the width of the grid, and the tiles get new places. The
  tile that had the keyboard last stays in view when the DM saw at least half of it, or half a view of it, or
  when the grid did not move since the DM pressed in a part of it. A tile that is taller than the view keeps the
  lines that the DM reads. When the DM moved the grid away from the tile to read another one, the grid does not go
  back. When a side panel closes at the width that it opened at, the earlier position returns unless the DM moved
  the grid.
- In Play the wheel moves the innermost column with room in that direction, then the grid. A sideways swipe moves
  a table or a tab strip under the pointer first, in the same way. Alt+wheel pans over
  any tile, and Alt+Up and Alt+Down pan too. In Arrange a plain wheel moves the grid, and Alt+Shift+wheel,
  Alt+PageUp and Alt+PageDown pan a narrow one sideways.
- Keep a chosen row height on this computer for all campaigns. `Automatic` clears it. Without a choice, the used
  rows of each layout fit the window (`fit_rows`), and a grid scrolls only when they do not fit at 48 px. In a
  window with room for more, a row stops at 120 px or where the starter's seven rows fill the window, whichever
  is taller. So the starter fills a 4K screen, and a grid of few rows leaves room free. An empty grid counts the
  starter's seven rows. The rows leave room for the fight strip. Completed actions move no
  tile. Arrange holds the count of rows from its start, so that a change of one tile leaves the others as they
  are. `Done` fits them again.
- **A new tile or pin goes where the DM sees it** (`placement::best`). Pin and `Add tile` ask the same function.
  For each place it makes the act on a copy of the grid (`placement::outcome`) and
  reads where the page then draws each tile: the fitted rows and the scroll that shows the new tile,
  or after Arrange the view that `Done` gives back. A change of the page's layout changes `viewport::Room::draw`
  with it. The first difference between two places decides:
  1. It covers no tile that the DM watches: Party, Current section, Fight, Lookup and the session's log.
  2. The fewest titles go out of view or under the new tab. A pin may cover a pin.
  3. The view stays where it is and needs no new vertical scroll bar.
  4. Party, Current section, Fight and Lookup keep their usual size.
  5. The rows keep the most height, so the other tiles keep theirs.
  6. It covers no pin, then takes no part of a tile: free room and an empty tile come first.
  7. The new tile is whole in the view, then as large as can be.
- An empty grid says `This grid has no tiles. Choose Arrange to add one.`, with an `Arrange this grid` button under it.
- **The band.** One `Read` row at the page's bottom edge, outside the grid's scroll, holds the grid names, the
  latest D&D Beyond roll and `Arrange`. With one grid, its name opens the grid's commands. With several grids
  whose names need more than a third of the width, the current name opens a menu to switch grids.
  **Show current section** stands before `Arrange` while that tile is behind another tab. Number names that
  repeat (`2 · Table`) in the band, previews and pin destinations. Rename opens with the saved name.
- **Preview.** Hover or keyboard focus on a grid tab opens a preview above it with the grid's name in
  `Strong` and a hairline box for each tile, with the tile's title where a whole line fits. It draws no tile
  content. None shows while a menu is open: the menu of a name stands at the same place.
- Ctrl+PageDown and Ctrl+PageUp show the next and the previous grid and stop at the ends. Ctrl+1 to Ctrl+9 show
  grid N. The grid shown and each tile's shown tab are UI state for the window and campaign, not part of the
  campaign's file. A change of grid keeps each tile's scroll place and caret.

### Play and Arrange

The page plays its grid or arranges it. Each handler checks at the event that the page still shows that grid in
that mode (`tile::on`, `acts_on`), so a control that the last frame painted does nothing after a change. Each
write names its target and changes the newest valid layout; a target that is gone refuses the write.

- **Play.** Tiles act. The DM can pin a reference, also beside a tile that gives it half of its place, and add or
  remove a tab. An empty tile offers `Remove empty tile`. A tile with content is moved, resized and removed in
  Arrange. When the control with the keyboard goes from a tile, the tile has the keyboard.
- **Arrange.** `Arrange` starts it, and the tile that had the keyboard in Play has it, else the first one in
  view, so the arrows act at once. `Done`, Enter on a tile and Escape end it. Return to the tile last
  used in Arrange. Otherwise keep the last tile from Play if its title is in view, then the first title in view,
  or `Arrange` in a grid with no tiles. It works without a
  session. Tiles show their content without live controls, links or editors, and Play's selection and scroll stay
  as they were. Current section and Section draw the words of Play at the same place (`TileProse::still`). A tile has a hairline frame outside its text edge, so its title keeps its place in both modes.
  The title line ends with Add tab, Tile actions, the settings gear and `Remove tile`; a small tile puts them in
  Tile actions. Guidance stands above the grid, and a free cell shows a faint dot. When Lookup or Trackers needs
  the grid's Lookup tile, offer `Done and open Lookup` or `Done and open Trackers`. An open form of Arrange keeps
  its changes in a local draft.
  - **Move.** Drag the tile's body. An outline at whole cells follows the pointer with the tile's title: accent
    where the tile can go, warning with `Taken by “Party” and “Fight”` where it cannot. When each of two tiles fits the
    other's place, the outline says `Swap with “Party”` and the release swaps them. A drag near the edge pans
    the grid. Escape, an outside change of the tile and a change of the grid's measures drop the drag without a
    write.
  - **Resize.** A 24 px handle at the bottom right corner changes the spans. It stops at the kind's least span,
    at column 12 and at another tile, and says `Stops at “Lookup”`.
  - **Edges.** The gap between tiles is a handle over the whole line where they meet. A drag moves the line, so
    the tiles at one side get what the others give, as far as each keeps its least span (`Grid::slide`). One
    Undo takes it back. Shift with Right or Down moves the line when the tile beside it is in the way.
  - **Split.** Tile actions has `Split right` and `Split below`: an empty tile gets a half. In Play the pin map
    offers the halves, and a drop of `Pin…` near the edge of a tile takes one.
  - **Another grid.** Tile actions has `Move to grid “Notes”` for each other grid. The tile gets the same cells
    where they are free, else the first free place of its size (`DmScreen::send_tile`). The page stays, the next
    tile has the keyboard, and `Show` in the result goes to the tile and its tab. One Undo puts both grids back. A grid
    that has Lookup takes no second one, and the item says so.
    Settings drafts follow their tile through a move, Undo, Redo and **Put the layout back**. A removed
    tile in a copied grid keeps its own drafts, even if the original tile moves into its place.
  - **Keys.** On a focused tile the arrows move it, Shift with an arrow changes its span, and Delete removes it.
    Keep the move and resize keys in view beside Lookup.
    Delete on a tab of its title line removes only that tab.
    When another tile has the same title, the result names the place: `Removed “Party” in Table, column 1, row 1.`
    Name the obstacle or the least span when a key cannot act. F2 renames the grid, in Play too.
  - **Add.** `Add tile` and `Add tab` list **Entry** first, then the kinds, each with one muted line
    that says what it shows (`Spec::about`). `Add tile` also offers an empty tile.
    Section asks for a heading and Quick actions for its actions first. Cancel leaves the grid as it was.
    The new tile gets the keyboard. A free cell under the pointer shows `Add tile here` with the same menu
    as `Add tile`. The tile goes there. An empty grid shows it at the top.
    A new Section or Quick actions draft keeps the chosen cell through a restart. The draft menu
    names its column and row. If the cell no longer fits, Save keeps the draft open. Escape keeps
    it for a retry after making room. Drafts without a chosen cell still use automatic placement.
  - **Grids.** `Add grid` asks for the name, with `Grid N` filled in, and adds nothing before the DM confirms.
    `⋯` holds `Rename…`, `Duplicate grid`, `Move left`, `Move right` and `Remove grid`. The last grid cannot be
    removed (`A DM screen has at least one grid.`). A right-click, Shift+F10 or the Menu key on the name of a grid
    opens the same commands for that grid, in Play too (`grids.rs`). The page stays, but `Rename…` and
    `Duplicate grid` show their grid. A double-click on a name in Arrange renames it.
    `Row height` is a menu: `Automatic`, `Compact` and `Large`.
- **Undo.** The layout has one ordered history (`DmScreen.acts`) for Ctrl+Z and Ctrl+Shift+Z, and each step is
  one act of the DM: a run of arrow keys that moves or resizes the same tiles is one step (`screen::By`), and
  another act ends the run. Undo and Redo put the exact tiles back (`DmScreen::turn`). They check first that
  these tiles are as the step left them. In Play the keys name a change on another grid or behind another
  tab and wait for a second press unless its Undo is visible. This includes a change to another grid’s
  name or contents, even when all names fit in the bar. The same rule applies to a change of grid order
  and **Put the layout back**. Play stays on the current grid.
  In Arrange the page then shows the grid and the tile that changed, and
  the tile has the keyboard. A change ends the results of the objects it changes; a swap or split belongs to
  both tiles, and a move to another grid to the tile in both grids. The keys still reach those older steps.
  When two results have the same words, add the grid, column and row. Undo puts back only its own objects and keeps the later
  changes of others. When all changes are undone, the file has its original bytes, or is removed if Splat made
  it. When another tile holds the space or Lookup, Undo is refused and says why. Its button tries again. The
  keys pass over it until a step ends the reason: then Ctrl+Z takes that Undo first. A change of the file from
  outside ends all layout results. No step from before it goes back or forward, and the keys say why: `Nothing
  was put back. DM screen.json changed since.` If Redo cannot put back a grid name or section,
  **Recent actions** keeps the name, or the section’s note path and heading, for **Copy text**.
- **Put the layout back** stands before `Done`. It makes every grid as it was when Arrange began, and is one
  step too, so Ctrl+Z brings the changes back. It waits while nothing changed (`The layout is as it was.`), and
  when a pin from another page or a change of the file came between, also when a later step changed the same
  tile. The reason names no key: Ctrl+Z can refuse the older steps too.
- **Done** closes the layout message. A tile and a pin use the same result line as their pages.
  The footer keeps questions and refusals. A dialog shows its own refusal and stays open.

### The file

- `DM screen.json` in the campaign's root holds the grids, tile positions and tabs in order. Each tab has an id,
  a kind and its settings. Splat reads version 2 only; for another version it names the version and leaves the
  file alone.
- Without a file, show one grid, `Table`: Party above Fights and groups at the left, Current section over the
  whole height in the middle, and a tile with `What happened` and `Rolls` above Lookup at the right. The DM reads
  from Current section, so it has the most room. Save the grid at the first layout change or pin.
- Splat writes the whole file, one line for each tile, and only while the file holds the bytes it read.
  Otherwise it keeps the file and says `Your last change was not saved.` An outside change is read while the
  page shows.
- A file with a fault stops only the DM screen. The page says `Splat cannot read line 3 of DM screen.json.`,
  then the parser's words in `Small`, then the next step, with `Open folder` and
  `Use the built-in screen for now`, which starts at its top. `Arrange` waits with `Fix DM screen.json to arrange tiles.` The file needs
  one grid or more, an id for each grid, tile and tab that no neighbour has, and tiles that do not overlap; the
  fault names what is wrong. Splat never replaces a file that it cannot read.
- Keep each field, tab and tile that this Splat does not know through every write. An unknown kind shows
  `This tile needs a newer Splat.` in its place.

### The tile

- **Title line.** One `Read` row over a hairline: the title or the tabs, the tile's actions as icon buttons,
  then its status. A shortened title has its whole words in hover and in its accessible name. The tile with the
  keyboard has a 2 px accent rule in place of the hairline. Nothing changes size.
- **Body.** A `kit::Pane` whose body scrolls beside the scroll bar's lane, with a hairline at its foot while
  more is below.
- **Prose.** Current section and Section use `TileProse::new` to read and `note_editor::tile` to write.
  Pinned entries use `reader::entry::pinned`. The design lint rejects other readers and
  editors in DM screen code. Ordinary prose stops at `LIST_MEASURE`; tables use the full width. A tile that is
  wider than this measure has room for larger words: `Room::prose_size` gives the size to each of them, and the
  measure grows with the words (990 px). Tables and stat blocks keep their type, so that they show as much as before.
  At 1920 × 1080 the starter grid has the usual size and at 3840 × 2160 the larger one. Ctrl+F searches the tile.
- **A wrong reference stops only its tile.** Say at the empty state's place what is missing, by name, and give
  the next step as a link when the tile can take it. The warning icon ends the title line and repeats the words.
- **Keys.** F6 and Shift+F6 step through the tiles in reading order, then the band, among the window's other
  panes. While Alt is down in Play, the first nine tiles show their numbers; Alt+1 to Alt+9 go to tile N. A
  typed character belongs to the field that has the keyboard. The tables in `src/gui/pages/screen/keys.rs` hold
  the page's keys, and the Keys panel (F1) lists them under `On the DM screen`, `In a tile` and `In Arrange`.
  F6 enters a new tile at the tile itself. Shift+F10 and the Menu key open its tab actions there.
  With the tile itself focused, Up, Down, Page Up, Page Down, Home and End scroll it.
- **Cost.** A frame where nothing changed costs nothing in the count of notes, entries or events. A tile builds
  only the rows in view.
- **Rows.** A list in a tile comes from `Room::rows`. The kind gives each item a key and a height, and each
  drawn row its content, name and act. Equal keys get a number, so each row has its own identity, and the
  keyboard stays with its item when the list changes. When the item is gone, the tile takes the keyboard.
  - Up and Down move between rows. Enter or a press opens or reads the item. A row can have a button inside its
    ring, up to two acts beside it, and a menu by right-click, Shift+F10 or the Menu key. A blocked act stays in
    place with its reason.
  - In a tile narrower than 320 px the controls go below the words. An act without room becomes an icon with its
    words as its name, or goes in the row's menu.
  - A kind may give one line of controls for the whole list at the tile's foot. Hide it when no row would fit
    above it, and offer its acts in a menu too.
- **State.** A result, an Undo, a refusal or a draft belongs to the owner of its data, never to a tile. A tile
  keeps only view state: scroll, caret, keyboard, caches, and a choice that ends when its data changes.
- **Settings.** The active tab's menu in Play and the gear in Arrange use `Change section…` and
  `Change actions…`. The form has `Cancel` and `Save` (Ctrl+S), and its unsaved values survive a close or crash.
  A draft of a section tab names the saved heading from when editing began, then the grid, tile and tab.
  Keep the tab number for tabs with the same heading. If a tab goes away, keep its heading in the review.
  If the tile changes in the file while the form is open, say
  `This tile changed in DM screen.json since you opened it.` Offer three choices.
  - `Keep editing` leaves the draft open without writing. The next save checks the settings against the
    version on disk at the time of this choice. If they have not changed again, the draft replaces them.
  - `Overwrite with my draft` accepts the same version and saves now if the draft is ready.
  - `Discard` closes the form and drops the draft. The file stays as it is. For a missing tile, offer
    only `Discard`.

Each kind has a least span, where a resize stops, and a default span for a new tile (`src/screen/kind.rs`):

| Kind | Title | Least (columns × rows) | Default |
| --- | --- | --- | --- |
| Current section | The section's words; `Current section` with no section | 3 × 2 | 4 × 5 |
| Section | The heading's words | 3 × 2 | 4 × 5 |
| Entry | The entry's name | 3 × 2 | 4 × 6 |
| Lookup | `Lookup` | 4 × 4 | 4 × 8 |
| Party | `Party` | 2 × 2 | 4 × 3 |
| Encounters | `Fights and groups` | 3 × 2 | 4 × 4 |
| Run | `Fight` | 2 × 1 | 3 × 2 |
| Quick actions | `Quick actions` | 2 × 1 | 3 × 2 |
| Due | `Due` | 3 × 2 | 3 × 3 |
| Rolls | `Rolls` | 3 × 2 | 4 × 4 |

### D&D Beyond rolls

- The list keeps the last 50 reports of the campaign, account and session in memory, newest first, with the
  local time of receipt. Lead with the reported total in a column beside the name; the accent marks the newest.
  Mark a private roll **Private** and drop a second copy of one message. A lost connection and a reconnection
  are rows of their own.
- The unread count stands beside the **Rolls** tab, and seeing the newest row clears it.
  While the DM reads older rolls the list stays still.
- One line shows the latest roll: in the run strip or header during a fight, else in the grid's band. In a small
  header it is the total alone. A press on it, the die beside the account in the rail or Alt+R opens
  the list near that control. A new roll never opens a panel, takes the keyboard, moves the line or makes a sound.
- Without a connection the tile links to Settings, and without a campaign link to Campaign. The rail says
  **Rolls offline** while the connection is down.
- A roll is a report. Splat never groups it, matches it to a target or changes the fight with it.

### Current section tile

- It shows one section of the session in the play bar, from just below its heading through its subheadings, with
  private reminders and their actions below a rule. Its title, or its tab, is the name of the section. At the title
  of the note it is `Whole note`, because the bar has the name of the session. The tile starts at the top when the
  section changes.
- No words stand twice on a grid. When a tile in front has **What happened**, a section that contains the log says
  `The What happened tile has these words.` in its place. Omit this message when the log is empty.
  When the visible log comes first and no one chose a section, start at the next section if there is one,
  even before the first log entry. Keep a chosen log on its heading and leave its words in the log tile.
  A log behind a tab changes nothing.
- It is the one place on the screen that changes the section. **Previous section**, **Next section**, the list of
  the sections and **Open note** stand in the title line. A tile with no room for them beside a name of 160 px has
  the list alone, with the other acts first in it. Ctrl+Shift+PageUp and Ctrl+Shift+PageDown step from each tile,
  and Enter opens the note at the section. Each way calls `planner::section_act`, which moves the section or says
  why not. In a section with no words of its own, **Open note** makes a line for them, before the next heading.
- **Next section** goes to the heading after the whole section, so to one of the same or a higher level: the
  sections under it are on the screen already. From the title of the note (`#`, its first heading) it goes to the
  first section in it. **Previous section** goes to the nearest heading before it of the same or a higher level. At
  an end the button says so.
- An open list keeps its rows. When the note or the session changes under it, each act in it says `The note
  changed. Open the list again.`
- A step by key, **Show in play** and **Show current section** in the band bring the tile into view, and its tab in
  front. After a step the keyboard stays where it is. A grid with no such tile says `This grid has no Current section
  tile. Choose Arrange to add one.`, and a step does not move the section.
- **Show in play** and **Resume session** on the Session page set the section too. A section that the note lost, or
  whose name is repeated now, shows no words: the tile says so and offers **Choose section**.
- It is read-only. A press on a task changes the draft of the session in play. When the section shows a
  task that must wait, the title shows a lock and `Tasks locked`. The lock and the task say why on hover.
  The task also says why on focus. Before play they say `Play this session to change tasks.`
  Links and dice still work. A change to a task has Undo. Undo and Redo check that its line still has the same words.
  An empty section says
  `Nothing under “Tower” yet.`
- With no session, show the same words as the play bar and `Open Session`. Say when the note is missing.

### Section tile

- It shows and edits the words under one heading: a heading of **this session's** note, so the tile follows to
  the next session, or a heading of **a note** by its path.
- When selected sections share a heading across tiles, show `This session` or the file name with enough
  folders to tell the notes apart. Include the source when measuring the title for the save status.
- Before play the tile reads this session's note and opens no draft. Its title shows a lock and `Play to edit`.
  A note that the tile cannot edit shows the lock and `Read-only`. This also applies in play while another
  note waits for the DM. A task explains why on focus and hover. Enter on the tile also gives the reason.
- While the DM writes in a session's note, show that note's save state in the tile title. Keep the same
  space for `Edited` and `Saved`. When the words of a status would crowd the title, keep the icon, its
  accessible name and its hint.
- **Change section…** and **Add tab → Section** open the headings in document order with the current one marked.
  A repeated name shows `Repeated` and cannot be chosen. **Choose another note…** opens the form: search by name
  or type a path, then choose or type a heading. A path that finds no note needs **Save without a matching
  note**.
- The body is the note editor as a window on the whole note ([Notes panel](#notes-panel)). The heading's own
  line is not in the window, and no key takes the caret out of it. A subheading on the first visible row stays
  in place when play starts. Blank lines in the editor stay available to type on. The tile shares the note’s draft,
  which owns the words, their autosave and their Undo. Ctrl+S saves the note. When the DM types a
  heading that ends the section, the window keeps the caret's block until the caret leaves it.
- While an input method composes text, the tile keeps its note and heading, so the text lands where the DM
  composed it.
- A missing heading says so and offers `Add the heading`, which appends it to the note, and `Choose heading…`.
  When the note's end cannot take a heading, say
  `Splat cannot add it at the note’s end. Add it in the note by hand.` An empty section says
  `Nothing under “NPCs” yet.` with `Write here`. An empty **What happened** also has `Add the events so far`, when
  the session has Timeline events.
- A repeated heading says `This heading occurs more than once. Rename it or choose another.` and shows no words.
- A note that the tile cannot edit is read-only in it, and Enter says why in the footer. **Open note** opens the
  session, or the note in Lookup. Before play the words are `Play this session to write here.` with **Play session**.
  They lie over the grid as a result does, because a press on a task is the usual way to them. When play asks a
  question first, the button is only in the bar.
- When the file of a World note changes under unsaved words, name the note and link to `Choose in Lookup`. The
  message at the foot of the page has the choices for a session's note. When a note's file is gone, name its path
  and offer **Copy draft text** for unsaved words.
- Ctrl+J and `Notes` in the rail open a new line at the end of What happened for the session in play. They
  select its tab first when it is hidden. A second press gives the keyboard back. Enter on a focused Section tile puts
  the caret at the end of its section, and on a line under a table that ends it. Later it goes to its last place.
- The Notes panel opens beside the grid only when no What happened tile takes words: the grid has none, the
  heading is missing or repeated, the DM arranges, or play has not started. Before play the footer says
  `The What happened tile takes words only in play, so Notes opened.`
- An open Notes panel closes when the DM comes to a grid whose What happened tile takes words, so each tile keeps
  its place after a fight. The caret goes on in the tile, and Ctrl+J gives the keyboard back to the tile that had it.
  The panel opens again beside a page or a grid without such a tile, unless the DM closed it or play ended.

### Lookup tile

- It is the window's one Lookup, drawn in the grid in place of the side panel, with its search, history and
  entry. A grid holds one (`This grid has the Lookup tile.`). A second one in the file says so and offers
  `Remove this tile` or `Remove this tab`.
- Ctrl+K and the rail's `Lookup` select its tab and focus the search with its words selected. Ctrl+T switches to
  Trackers and back. When the grid has no Lookup tile, they open the side panel.
- A link in another tile opens here and brings the tab into view. Back goes through later passages and then to
  the source tab. After Cancel or Escape in a choice of links, Back returns to the source tab even when
  the choice covered a tracker history. When both tabs share a tile, the linked entry has the keyboard,
  so Ctrl+F finds in it.
- From a Ctrl+K search, Escape closes the results first, then returns to the control that opened Lookup.
  A note keeps its caret. Changing the grid or leaving the DM screen ends the return.
- The tile has no Close. A short tile shows one result above its reader, and `Show all` expands the list.

### Placing a reference

- Pin from Lookup, World, Library, Party, the creature finder or the Session outline: with `Pin…` at the entry,
  or with `Pin to DM screen…` in the menu of a row (`placement::pin_command`). A Lookup row of a section has
  `Pin section…` (`placement::file_command`). A map of the grid shows each place as a button; its
  menu chooses another grid without a change of the grid in play. Name the entry above it and the action below it
  (`Add tab to Clues`, `Split below Clues` or `New tile, top left`). The focused map announces the selected
  destination as the DM moves or changes grids. Between the left and right edges, name each
  free place by its column. Between the top and bottom rows, give its row number too.
- The centre of a tile adds a tab, an edge splits the tile when each part fits its tabs, and a free area adds a
  tile. The map opens on the place that `Add tile` takes too (`placement::best`).
- When a tile holds the pin already, its centre offers **Select existing tab**. Choose a free area for a second
  copy.
- Arrows move by position, Page Up and Page Down visit each place in order, and Enter, a double-click or **Pin
  here** pins. Escape goes back without a write. On the DM screen the hint of `Pin…` says that it can be
  dragged, and a drag selects no words of the reader. In Play a drop near an edge splits the tile if both
  parts fit. The rest of the tile takes a tab. A drop in free space adds a tile. When the tiles
  stack in one column, a drop adds a tab only. Use the map to choose free space.
- At confirmation, check that the chosen file still holds the entry. If the file is gone, name it,
  leave the grid as it was and keep the map or search open. Keep the chosen destination above the
  map’s error message and offer `Try again`. Enter never chooses a different result
  after a scan removes the selection. If Splat cannot write `DM screen.json`, show the reason in the
  search and keep the words and selected file for another try. In Arrange and Play, if the destination
  grid or tile is gone or the tab to replace has changed, close the search and show the reason on the page.
  A later change of layout ends a refused Play search.
- A pin to a section of a named note needs one heading of that name. Check it again when the DM pins it.
  A Section tile for this session can name a heading before the DM writes it. When the layout changed, say
  `The grid changed. Refresh the map and choose again.` The grid menu waits for **Refresh map** too.
  Refresh keeps the chosen grid even if it moved. When it is gone, ask the DM to choose another grid.
- On the DM screen, bring the chosen tile into view. On another page, the result says
  `Pinned “Aboleth” to the DM screen, with “Party” in Table, column 1, row 1.` with **Show**, which goes
  to that tab, and Undo. Name the grid, column and row in Undo for a pin or replacement too.
  For an entry that the tile had, it says `“Aboleth” is on the DM screen, with “Party” in Table.`
- Name a tile by its shown tab and the number of others (`Fight +2`). Number tiles whose names repeat.
  Use this name in the result as it was before the pin brought its tab to the front.

### Tile tabs

- One tab gives the tile its title. Several share the title line. A name shortens only when the line has no room
  for all of them, and a long one before a short one. Keep the names whole before adding the words of a status.
  A Section can use one `XS` gap between names when that makes them fit. The count of new rolls has its place
  beside **Rolls** at all times.
  The active tab has the accent underline and the strip's one Tab stop; Left and Right switch from there, and
  Ctrl+Tab and Ctrl+Shift+Tab anywhere in the tile. The tile announces its active tab and tile number when it
  gets the keyboard. `N more` lists every tab when some are hidden.
- **Add tab** offers **Entry** and **Section** first, then each kind, and last the kinds that the grid has. When
  the tile is too small, give the least span the kind needs.
  Play shows the layout controls while the pointer or the keyboard is in the tile and keeps their space.
- The active tab's menu has `Move left`, `Move right` and `Remove tab`, each with Undo. Removing a tab shows its
  neighbour. Removing the last tab removes the tile. Undo restores both. An empty tile read from a file
  says `No tabs.` with `Add tab`.
  In Arrange, the mixed Tile actions menu says `Move tab left` and `Move tab right`.
- Each tab keeps its own scroll position and caret. Name a pin by the entry's current name; add the source when
  names repeat.

### Pinned entries

- A **pin** is an entry kept as a tab. It shows its entry only while exactly one file gives it. Otherwise it
  names the files
  (`More than one file has “Wolf”: a.md and b.md. Splat shows none of them. Keep one in Library.`) or says that
  Splat cannot find the entry, with `Replace entry`. A replacement keeps the tab's id and place.
- **Add tab → Entry** and Alt+N open a search in the strip's place with up to eight results. Say when more
  match. Place results below the field or above it when they need more room. Scroll the list to show the
  selected row and keep the field in place. Leaving the tile hides the results. Return to the tile to
  see the same words and selected row. Before submission, a pin or Undo in another tile keeps the
  search. A change to the
  tab strip ends Add. A change to the missing tab ends Replace. Keep a failed replacement’s reason
  and the hint about more matches outside the scrolling list. Scrolling with the wheel keeps the selection. If the selected
  row is partly or wholly out of view, Enter shows it first. Enter on a visible choice or a click
  pins it as the last tab or replaces the missing pin, with Undo.
  A result that more than one file gives says `In more than one file` and cannot be pinned.
  If several files claim a saved pin, Play, Arrange and the map name each path, including its folders.
  Give the source too when the files come from different sources. A tile shows an entry it already holds
  without adding a second copy.
- Keep a creature’s challenge rating beside its name in a narrow result. Speech gives the full details.
  For catalogue entries with the same name and kind, show Lookup’s source or file on the next line. Keep that clue
  in the pin map, saved name, tab, hint, spoken name, result and Undo, also for a replacement.
- In Arrange, mark the short party sheet and creature facts as a summary. Show each creature fact once.
- The body is the read-only Reader with its dice, roll tables and links. A press on a link opens it in Lookup.
  Ctrl with the press pins it as a new tab here. **Open in Lookup** opens the pin itself, and so does Enter on the
  tile. A pinned party member has **Open in Party** in its place.
- A World note says first who or what it is, in one small muted line: `NPC · toll keeper · alive · North Gate`.
  Then its words start. A note without words says `Nothing written yet.` with **Write here**, which opens it in
  Lookup with the caret in the text. The tile has no `File and source`, because `⋯` in Lookup opens the file.

### Party tile

- One row for each player with the party bar's parts, then the player's conditions in the run's words and colour.
- The type grows with the tile (`RunScale`, 26 to 68 px a row). The tile shows every player first, or as many
  whole players as it can, then passive Perception, the most of each first name, and AC. Then it takes the
  largest type. The largest size waits until every score is in one line. A wider tile never has smaller type,
  but for the step where the party's rests get their line. A small tile has tight rows of 26 px.
- Larger text comes before the portraits. In a size, one line with every score comes first, with the portraits
  while there is room for both. In that line a condition can take the save DC of its own player. The rests stand in a
  row only when it shows every part. Where no size has the room for whole names, the end of a long name goes before passive
  Perception.
- When first names fit, align the columns across players. If temporary HP needs more room, move HP to the
  left in that row only. In a narrower tile a player takes two lines, with the scores beside the name and
  the HP under it, or three.
- Keep at least `XS` between the name or its condition mark and the HP. Temporary HP always shows as a
  number next to HP. Keep `+5` when `+5 temp` does not fit. In a table this can cost the player a score or the
  end of the name. Use the short name from the Session bar if only an ellipsis would fit beside a condition
  mark. On a separate HP line, use the smaller HP type for that player if needed and put the HP state icon
  beside the name when it cannot fit beside the number.
- The form follows the names, the maximum HP and the scores. It never follows the state of one player, so a hit
  or a condition moves nothing in another row. Conditions show their names and times (`Bless 10 · Prone`).
  With less room the times go, then this player's last scores, and then the last names (`Bless · Prone +1`).
  In a three-line row, use the space beside the full first name for conditions before dropping a score.
  Before giving up AC in a table, put the conditions under the name or scores if all the players still fit. Reserve
  this height for every row so a new condition moves no other player.
  Passive Perception goes after them, before the last name of a condition. Where no name has room, a mark in
  the conditions' colour stands beside the player's name. Hover names them all.
- Enter or a press opens the sheet in Lookup and leaves the keyboard on the row. A player that Lookup cannot
  read opens in Party. When Lookup is a tab of the same tile, Back returns to the row. The row's menu has **Open in Party**, **Pin…**, the player's rests when the
  sheet can take one, and the party's rests. When no party rest can start, one **Rest party** says why.
- The end of the title gives the HP source and its age, with the whole status in hover. In a narrow tile this
  line stands under the title until the source and age fit beside **Rest party**. The sheet icon can stand for
  `Sheets` beside the age. Keep a player in view before giving the source a second line.
- **Rests.** A player's row has a short and a long rest while the pointer or keyboard is on it. **Short rest** and
  **Long rest** for the party stand under the last player, and the hint says who rests and where the rest goes:
  `D&D Beyond and Splat` or `Splat only`. In a small tile the players come first: both rests then go into one
  **Rest party** menu in the title line. Where that line has room for one button beside its menu, this one
  takes the place of **Add tab**, which Arrange has too.
- Party's header and the session's plan offer the party's rests too. The words, the question, the reason and the
  result come from one place (`src/rests.rs`). A menu says where the rest goes, and each item that is off says
  why. With no session in play, the menu has the way out: `Play Session 8`.
- A long rest that the DM only adds to the Timeline heals nobody. Its result says so
  (`The party’s HP stays as it is.`) and offers **Start at full HP**.
- Without a connection or a linked player, a party rest goes on the Timeline of the session in play at once,
  with Undo. A counted long rest supplies full HP under the
  [starting HP rule](sessions-and-timeline.md#starting-hp-and-rests).
  A party short rest spends no Hit Dice.
  A double click is one rest. A later press adds one more, and the result counts them:
  `Added 2 long rests to Session 8.` Each Undo takes the last one back, with its tick in the plan. When the DM
  changed that line since, the plan keeps it and says why. The warning stays with that plan through
  a player’s own rest, **End play** and play of another session. Dismiss it or take another party
  rest in that session to clear it. Only the plan in play can start a party rest or show the
  question and the sheets’ answers. A reminder that Splat could not check when it added the rest
  has its own warning in the same places. It follows the Timeline action through Undo and Redo.
  It ends when the event changes, the history ends or the DM dismisses it or rests that party
  again in that session. Party and the DM screen name the session when it is known.
  An event that changed or went no longer
  counts, and a refused Undo says why in a line of its own.
- A rest that goes to D&D Beyond asks first where the DM chose it: in the footer of the DM screen or of Party, and
  under the **Add** strip in the plan. Name the rest, count the sheets, name who is skipped and say that D&D
  Beyond cannot undo it. `Cancel` comes first. When what the rest would do changed under the question, ask again.
  When the rest cannot go any more, its reason takes the place of the question, with `Cancel` only. The reason
  goes when the rest can go again. One player's short rest also offers the choice of Hit Dice in Party. The
  dice open on the sheet after the read that they wait for, unless the DM left the sheet. With Combat sync
  off the choice is off and says why. One player's rest goes to that sheet only and adds no event.
- Block a rest with its reason during an open fight, while another rest waits for its answer, and when no sheet
  can take it. A party rest also needs players, a session in play and a readable Timeline.
- The result says what went on the Timeline and what each sheet answered. `Undo add Long rest` removes the event
  only. A sheet that did not take the rest is a fault line of its own with its reason. The line stays through the
  rests of other members, until the DM closes it or that sheet is asked again. Each line has its own
  Dismiss, including the warning when the plan cannot tick the rest. The count of sheets stays the same.
  A sheet refusal or a warning about a tick that could not follow Undo or Redo stays with its
  campaign. Hide it in another campaign. Taking a rest there cannot clear it.
  The DM screen and Party show the last rest until the next one. Its line ends
  when its event has a newer act.

### Encounter tile

- **Fights and groups** lists the open fight with its round and the way back to it, also when a newer one is
  paused. Then come the paused fights of the session in play, the last fight that ended, what is still to come of
  the plan in its order, and the other fights that ended, muted and without a button. A row
  has the name, then the second line of its **Events** row, with the difficulty before the creatures. A plan line
  whose fight is paused in this session can start one more. Give long details a second line in list order
  before giving any a third. Use spare lines for the remaining words. Give the whole detail to speech.
  When it is cut, show it on row focus and hover. Keep the button beside the name and detail, or below
  them in a narrow tile.
  The row changes no selection on the Session page.
- A fight's button is the plan's action: `Start fight`, `Resume fight`, `Continue fight` for the last fight that
  may still go on, or the strip's return action. A group's is `Edit group`, or `Add to fight now` during a
  fight, which stays here and gives a result with Undo. A refusal shows in the footer.
- Enter or a press on the row opens the encounter or group in Lookup. Only the button starts or changes a fight.
  An encounter or a group reads as the DM needs it at the table, in a tile and in Lookup: each side against the
  party in a table with the count, AC and starting HP, then the party by name, the difficulty, a round limit that
  the DM set, then the text. The lines, numbers and sides are those of the preview in Encounters.
- A plan line that names two files says `2 files match:` with the paths in hover, has no link, and offers
  `Open Session`.
- If a note’s fight links cannot be read, show the file and **Open Session** above the other rows.
  Keep the fights with Timeline events and the groups.
- With no line at all, say `No upcoming fights or groups.` and offer `Open Session`. When the session's file
  cannot be read, name it.

### Run tile

- **Fight** gives the round and whose turn it is, the turn reminders, then the order of the turns: the name, the
  conditions, the HP state, HP and temporary HP. Keep the copy number on a short name. Shorten `+5 temp`
  to `+5` before moving HP under the name. Give conditions a line when they would crowd the name.
  As on Run, a star marks the current turn and a chevron marks the next. When one creature has both turns,
  keep the star. Show as many whole rows as fit. A short list starts at the current turn and ends with
  `N more`. When the next row has no room, name it on that last line. Reserve room for the count.
  Shorten it to `+N` when the next name and its copy number need the space. When the current row
  would push out the last line, keep its name in the heading and use the row for HP and conditions.
  Count only participants that the
  heading, rows and last line have yet to name. Omit a zero count. Hover over a shortened name in the
  heading, a row or the last line to see it in full. Enter or a
  press opens the Run page. Without a fight, offer `Open Encounters`.

### Quick-action, Trackers and Due tiles

For Undo and Redo, a tracker action is in view when Trackers is open or the DM can see its whole
Undo button, value or Quick action. A Due tile counts only while the text of that notice is in view.
An empty tile, a clipped control, another grid, a hidden tab and an Arrange preview do not count.

- **Quick actions** shows the tracker actions chosen in its settings, nine at most, one for each digit. The form
  has a checkbox for each action in play and, beside it, the key order with Move up and Move down. The digits 1
  to 9 press the buttons while the tile has the keyboard, and each button then shows its digit without moving
  its label or effect. While an amount field is open in any view, the digits do nothing and the tile says `Number keys paused`.
- An action that asks for an amount opens the field in the button's place. An action that is not in play keeps
  its place and digit as muted words with `(not in play)`. When two chosen actions share a label, show each
  tracker’s name in the tile and both lists in **Change actions**, even if the tracker has no actions left.
  Let the full message wrap in a narrow tile. When the file names more than nine, show the first nine, say
  `This tile shows nine. 3 more are chosen.`, and keep the rest in the file.
- When an amount field closes, the tile has the keyboard, so the next digit presses the next button. When the
  control with the keyboard goes (the Undo of a result), or the DM comes back to the page, the tile that had the
  keyboard last has it again (`screen::last_tile`), also when the amount field that had it is gone.
- **Trackers** shows every tracker in play, the pinned ones first: the name, which opens Trackers, the value with
  its goal in one column at the end, a link to what is due, and the actions with the same buttons and amount
  field as Quick actions. Keep the list within `LIST_MEASURE`. The actions stand in the line when
  every line has the room, else under it. Use compact padding below if it fits all actions in one row.
  Give the focused tracker’s visible actions the same clearance from a result as in Lookup.
  After Enter in an amount field, the tile has the keyboard. Keep the result clear of the same row.
  A link to what is due comes after them, so a press that makes a notice due leaves its button in place.
- **Due** lists the notices that are due, each with as many lines as it needs and the room allows. The row
  puts the controls beside the words or below them. On a wide row keep them close to the longest
  line of the notice, its effects and its link. Keep `Done` available when possible. Prefer the
  shorter row that shows the remaining rolls and checked changes in full. Allow a separate line
  only for controls or a link below the words. The row
  opens the notice in Trackers. `Done` applies the checked changes and stands only while no roll waits
  and the row shows all of the changes; otherwise the button is `Review`, which opens Trackers.
  Show the link to Trackers beside `Done` only. The row says
  `2 rolls to make` while rolls wait: each name of a table is one roll. `Dismiss` (Delete) ends the notice
  without changes. A grouped notice also has its series in the menu.
- Say `Day notices paused` or `Some notices may be missing` with a link to Trackers when the clock or a rule
  cannot be read, and keep the notices that work. With nothing due, say `Nothing is due`.
- The Quick actions and Trackers tiles keep an open amount when the same button gets a new effect.
  Keep its label, width and place on its own tracker and line. In the field, show `Esc` while the
  effect differs and `Enter` when the original effect returns. Omit both hints if the field has
  too little room for `Enter`. Escape cancels the amount.
  Only Enter can apply it, and only to the original effect.
- Trackers owns the result of the three tiles, and the window shows it with its Undo. When the trackers'
  file cannot be read, they point to Trackers for the repair.

## Party

### Members

- One horizontal ribbon under the header holds the members: portrait, name, class and level (`Fighter 6`), HP
  with its bar and state, temporary HP, AC, PP, Ins and DC. Under the name, the conditions that hold now come first.
  The class and level, `Guest` or `By hand`, the sync state and the source of the HP follow, and each shows only when
  it fits whole. A failed read gives its warning, `Last read` and the age of the last successful read before
  the class. When these need the line, the condition moves beside the name. A state without room keeps its icon.
  Hover and the accessible name give all of them in full,
  with the sheet's conditions during a fight. Use `—` for a missing number.
  HP and its state start at the left edge of the bar, and AC and DC end at its right edge. A sheet with no value yet
  says `Not read yet` under the name and shows no numbers.
- The ribbon has one keyboard stop (`Keys::strip`). Left and Right move. Home and End reach the ends.
  The sheet follows after a pause. Enter goes to its tabs or the Name field of a member made by hand.
  Scrolling alone keeps the open sheet. A choice from the picker, the party bar or the DM
  screen brings the card into view.
- Below 720 px, for example beside Lookup, the members are a list (`Keys::fill`). Each is one row: who at the left,
  and the card's numbers at the right. Up and Down move.
- **One member is current** (`Party::current`): the one that is open, or was open last. It has the mark, the keys and
  **Find member** start at it, and a wide page opens it by itself. When it leaves the party, its neighbour becomes current.
  The form of a new character has no mark.
- **Compare** stands after the cards, over `Party inventory`. It puts two tables in the place of the sheet: passive
  scores and saves (`Str`, `Dex`), then senses, languages, Hit Dice and spell slots. Both have the width
  `LIST_MEASURE`, or that of a narrower page. The best number of a column is bold when
  members differ. A press on a card goes back to that sheet. On a page below 960 px where it stands alone, it shows
  only its icon, so that five cards fit. Both Tab and hover show its name. A party has `Compare` from two characters on.
- **Find member** searches name, class and conditions. It shows only when the page can hide a member: the ribbon
  has more cards than fit, or the page is below 720 px. A page below 720 px has it and `Combat sync`
  in the line above the list or the sheet, and not in the header, so the words of the switch and of the state show.
- Use the open fight’s AC, initiative bonus and HP. On a sheet show `Spent in this fight` until
  the sheet confirms that Inspiration is gone. A character made by hand keeps the saved fields in
  the form and shows any different fight values above them. Outside a fight follow the [starting HP rule](sessions-and-timeline.md#starting-hp-and-rests)
  for each player, including newer corrections on Party. The header names the source of most members once,
  when it is not the sheets. On a narrow page, put the common source above the list instead.
  When one sheet replaces the list, the header uses that member’s source. On a sheet or form
  that replaces the list, show the source under the member’s HP so a short header cannot hide it.
  A known starting maximum for a character made by hand counts as its own source. An unread sheet has none.
  A card names a different source (`Glance::mark_sources`). When temporary HP comes from another place,
  name it separately in the card hint, the accessible name and the member reader. The party bar and the
  DM screen’s tile name a single exception (`After the long rest, except Ana`, `Party::glance_source`).
  With two or more exceptions, say `HP sources vary by character`. Sync edits the sheet’s own value.
- The row menu of a linked member has `Open on D&D Beyond`, for a change that the DM makes there, and
  `Copy sheet details`: what the import made of the sheet, for a report. The page shows none of it.
  `Delete character` is off there and says that the character leaves on D&D Beyond.
- The [header](#page-headers) has `Find member`, the `Combat sync` switch, the state, `Rest`, one button for the next
  step to the sheets and `New character`. `Rest` opens the party's [short and long rest](#party-tile). It keeps its place and width when a
  rest is off. The button to the sheets is `Connect D&D Beyond`, `Open Link and folder` or `Refresh party`; the
  last waits with the retry time after a failure. If the first roster read fails, put the reason and retry
  time above **Refresh party** and keep **New character** secondary. Before the first successful read, the member’s name from
  the roster heads the sheet. A screen reader announces the heading. The sheet has the same button beside
  `Not read yet.`, because the header of a narrow page can have it in `⋯`. The button stays during a read. The
  state gives the connection, `Last read …` and the HP source. While Splat is connected, the icon alone gives the
  connection when the state has one of the others to say. It is the header's news, so a background read moves no
  control.
  The switch keeps the DM’s choice through a lost connection. When offline, the header gives `Offline`
  and the age of the open sheet first. It adds `Sync paused` if the switch is on. If the connection drops
  during sync, the rail also says `Sync paused`. Reconnecting resumes sync.
  When the open fight has its own sync off, the state says `Party sync on. This fight: off`.
- An empty party says `No characters yet` and offers `New character`, then the step to the sheets. Splat opens
  the last character of each campaign again on this computer. A linked character that the saved copy lacks
  keeps its place until the roster comes and says who left.
- Below 720 px the open sheet, form or inventory takes the list's place, with `Party` as the way back to
  the list, never to another of them. The list then has the keyboard.
- The page's footer holds questions and faults. These include a rest's question, a failed read,
  sheet files with the DM's own edits, storage warnings and a character note that Splat cannot read.
  `Replace with D&D Beyond sheet` keeps each edited version as a copy. Each file has its path and its own
  `Show file`. One file shares the line of the choices, and several stand under the words. The result lists
  the copies in the same way. When the edited files change after the press, nothing is replaced, and the
  message says so and asks again.

### The sheet

- A sheet's labelled fact has one form, `Label: value`, with ` · ` between values. `kit::fact::fact_line` draws
  it with a muted label and keeps each dot with the word after it. The `fact-by-hand` lint finds local copies.
- The checks stay at the left in their own scroll: six rows of abilities with score, check and save, then the
  facts, with the skills in one list beside them. A check, save or skill is a `RollNumber`. Mark proficiency,
  expertise, half proficiency, advantage and disadvantage, with their full words for the keyboard and hover.
  Keep each table within `PANEL_MIN_WIDTH` so numbers stay near their labels. When the facts
  below the abilities are wider than that table, keep the table next to Skills. Keep the whole skill row
  and the ability name and score inside their roll targets. When a third column fits beside the two
  tables, use it for the facts.
- The facts start with the HP (below 720 px it stands above the sheet), the conditions, or `Conditions: None`,
  and the three passive scores, then initiative, speed, proficiency bonus and inspiration, then
  **Resources left**, the defenses and senses, and the languages and training. Short facts stand in one line that
  wraps. Death saves show at 0 HP or while one is marked, from the place that supplies the HP: the open fight or
  the sheet.
- **Resources left** counts what is left, never what is spent, with the spell slots first: up to six marks,
  filled for what is left, and the number (`3/4`). Say `not read from the sheet` when a class gives spells of a
  level and the sheet gives no slots. When a long rest in Splat gives the HP and the sheet does not know it, one
  line under the group gives the sheet's HP and says that such a rest fills only HP (`Party::rest_note`).
- The tabs at the right are **Stat block**, **Equipment** and **Background**. The state of the sheet's sync
  stands at the end of their row. Keep a text filter above the scroll on Stat block and Equipment.
- **Stat block** has Actions, Spellcasting and Traits. It fills up to four columns of at least 360 px
  (`stat_block::columns`). From two columns Equipment stands beside them, and from four Background too; a page
  that stands there has no tab. A filter moves no column.
- An equipment heading and its quantity use at most one 360 px sheet column. The name and item details
  wrap within the heading. Keep the quantity a separate target when the DM can change it. The open
  description can use the full reading measure.
- Name each group in a gold heading. An attack is one `kit::action_tile`; an attack that belongs to a spell shows
  with the spell. An action or a trait is its text after its name (`text::run_in`). Leave out an action when
  the trait of its name says its words, as one run of whole words (`plain_words`). A text over 420 characters
  shows its start with `More`; a search shows it whole. Group the spells by level beside their slots. Cantrips
  come first and spells without a level last.
- A spell tile shows range, casting time, concentration and the other limits that the sheet gives. A press opens
  the spell's text directly below the tiles of its level, one for each character, with `Read in Lookup` when the
  library has the spell. Escape closes it and gives the tile the keyboard. Show the sheet's own words and
  numbers; Splat works out no upcasting. Only an attack that the sheet gives can roll.
- The seven common actions stand as links at the foot of Actions. A press shows the rule under them, and the page
  stands still. An action with no rule in the library opens Lookup's search (`ContentIndex::action_rule`).
- `Notes` in a character's heading opens the DM's own World note about them, `<name> notes`, in Lookup. While there
  is none it says `Add notes`, and the press makes the note with a link to the character. The note's id comes from
  the character's (`Lookup::member_note`), so a new title keeps it. Another note or character of the same name is
  not it, and a taken title gets a number.
- The filter searches the groups on the page with their facts and text. On a sheet with spells, **Filters**
  chooses `Prepared`, `Ritual`, `Concentration` or another state of a spell. The words `Ritual: fire` do the same
  from the field.
- A sheet has one search field. Its words, its keyboard and the chosen filter stay when the tab or the width
  changes; its hint names what the shown part finds. Typing chooses the page that shows. `All spells` ends the
  filter, and so does a sheet with no spells (`sheet::offered`).
- The search and the rule for an action compare `plain_words`: no capitals, a line break as a space, and no
  punctuation or bracket around a word. A number, its sign and dice stay whole.
- The run shows the same pages under the same names in its panel (`page_body`), with the row's live values and
  its own rolls. The panel is narrow, so Actions, Spells and Traits each have a tab there. See
  [Header and selected participant](#header-and-selected-participant).

### Characters made by hand

- The form has Name, Level, Class, Armor class, Maximum HP, Initiative modifier, the three passive scores,
  **Guest** and the conditions of a linked character, in the same boxes (`condition_boxes`). A fight starts with
  the conditions of the note. What happens to them in the fight stays there. The conditions stand beside the fields
  where three columns of boxes fit there, else below them. The level of Exhaustion that the note has keeps the words
  of the note. It uses [the save row](#the-save-row) and Ctrl+S. The first wrong value shows under the row, on a
  line that is there from the start (`SaveBar::steady`), so no field moves. A value that is still missing shows
  only after a Save (`ByHand::bar_state`). Enter in a field saves, as Ctrl+S does. The first save keeps the form and
  the field with the keyboard (`ByHand::opened_new`). Escape leaves a new form with no words in it, as `Cancel` does, and
  the button that opens the form has the keyboard. `Guest` is only a label: a guest
  counts as any other character until the DM deletes it. A name that another note in `Characters` has is refused
  with words about the name, not about the file.
- The form of a saved character with changes keeps its place: opening another member or New character says
  `Save or discard this character first.` If the file changes, the file choices replace that reminder.
  The form of a new character gives way, as on Escape. `New character`
  opens it again with its words. In the drafts menu, the locked campaign switcher and the close
  prompt, start the waiting form’s name with `New character`, even if both names match. If the
  saved character has changes, say to finish that edit first. The words of both survive a close or crash.
- A save changes only the values that the DM changed and keeps every other word of the note. When Splat cannot
  write a value back without loss (a comment in it), Save refuses and says why. A note with two classes shows
  its class and level read-only.
- When the note changes on disk, refresh a clean form. Under unsaved values, keep both: show `On disk: …` beside
  each field that differs, with `Keep my edits` or `Load the file`. The message explains that Undo after loading
  restores the DM’s draft. When the note is gone, `Keep my edits` saves the character again.
- Discard and `Delete character` give a result with Undo, one for each character. Delete moves the note to the
  [Trash](#files-and-recovery) only while it holds the words Splat read, and Undo writes the same bytes back
  only while no other note stands there.
- Two notes with one id are both named as faults, and neither is a member until one is left.
- A warning about one note offers `Show file`. If Splat cannot confirm that this campaign owns
  `Characters`, Party leaves the folder alone and offers `Open folder`.
- The portrait is the first image that the note embeds outside code (`![[ana.png]]`), found as Obsidian finds
  it; otherwise show the initial.

### Combat sync on a sheet

- The header's switch starts and stops sync for all linked sheets of the campaign on this computer. Each fight
  has its own setting. A stop with work outstanding asks first and names the characters: Splat keeps the
  changes, cancels a rest that has not gone, and asks about the values when sync starts again. The close prompt
  and the review give the same next step for each sheet. When connected with the sheet available, turn
  `Combat sync` back on to review changes after a stop.
- The DM changes a value where it stands (`Values`, `kit::Value`): HP, conditions, Inspiration, slots, uses,
  coins, the quantity and charges of an item, and a companion's damage. A press opens its numbers under it, with
  the keyboard in the first and its text selected. A press on Inspiration changes it at once. What D&D Beyond
  works out (maximum HP, AC, scores, Hit Dice) stays text. Lookup, the DM screen and the run's sheet show text.
- Enter sends a valid number and closes the layer. Leaving the field sends it too: Tab goes on through
  the buttons to the next number, and a press outside closes the layer. Escape takes the typed number back and closes
  the layer. Enter in a wrong number keeps the layer open with its correction (`Stepper::in_layer`), and so does the first Enter
  after a read replaced the typed number. A wrong number in
  another field of the layer goes with the layer.
- One function says who holds a value (`Party::hold`), and both the layer and the write ask it. The open fight
  holds the HP, temporary HP, death saves and conditions of its members: the layer has `Open in the fight` and no
  number. The press opens **Edit** there with the keyboard in `Current HP`, or the conditions. When nobody can change a value now, the layer gives the reason and one step (`Turn on Combat sync`,
  `Connect D&D Beyond`). Such a value has no underline (`Value::waits`): its hint gives the reason, and its press
  still opens that layer. The same holds for a sheet that the DM cannot edit and for a value that Splat cannot read.
  While Splat reads the sheet, and after a read that failed, a value keeps its underline.
- Splat keeps the HP and temporary HP that no sheet can have now: those of a linked character without a
  connection or with sync off, and those of a character made by hand (`Party::set_own`). The page shows them
  as `From the Party page`, this computer keeps them, and the next fight starts with them. They count while
  nothing newer gave the member HP: a fight, a paused fight that goes on, or a long rest of the same campaign takes
  their place, and its Undo gives them back. They stay when the DM deletes the fight or takes back the
  rest that they came after. The next fight is still newer: `Book::next_order` starts above each order that a
  number remembers. A counted rest waits while its session is still to come (`Sessions::is_to_come`), and then takes
  its order (`Book::play`). Party counts the rests that playing the current session would order
  (`Sessions::ordered_by`). Setup uses the same rule for the session in its header. When the sheet can change again, the
  layer shows both numbers with `Send Splat’s value` and `Use D&D Beyond’s value`.
- `Story::start` in `crates/campaign/src/party_hp.rs` gives each player’s
  [starting HP](sessions-and-timeline.md#starting-hp-and-rests). The story has the fights and the rests
  in the order of play, and a number of the DM keeps its place in it. The page shows the answer. Each setup and a
  member who comes late read the same answer from a `Carry`, which only the story can make. A setup keeps for each
  player a `Mark`: how far it read the story, the sheet and the page, and the number that the DM set in the setup,
  with what Party gave before it. `Carry::follow` compares the mark with them while the setup is in the window
  (`Splat::update_setup`). Do not work out this HP in another place.
- In a number that counts from 0, `−9` and `+5` change it by that much, up to its limits (`Stepper::amounts`).
- After a fight or a long rest in Splat the page shows that HP, and the number starts from it. The sheet then
  speaks for the one value that the DM sets. The others stay as they are.
- A change has Undo. All the changes in one open layer are one act, also of two values. A change outside Splat, or
  another limit of the count, ends the act. An unsent change goes back here, a sent one goes to D&D Beyond again.
  After a fight, Undo gives the sheet its own old value and the page the fight's, and so does a discard of the
  unsent changes. Undo refuses when a value changed since then.
- A slot or a use that the import has no pool for, such as those of a character with two casting classes, stands with
  the others as `2 spent, limit unknown` (`Party::other_pools`).
- A slot, a use and a charge count what is left, as the sheet does. An unsent count keeps the number that the DM set
  and the limit of that moment, also in the draft (`Count`).
- The state of the sync in the tab row uses the run's words (`sync_status`). A press opens the read state, what
  this sign-in or Splat cannot change, all conflicts, and the rests.
- `Refresh party` reads the sheets and the open sheet's combat values. In the run, where the header has no such
  button, the panel has `Refresh sheet`.
- A conflict shows both values with `Use D&D Beyond’s value` and `Send Splat’s value`, or
  `Keep Splat’s value here` when the sheet cannot take it. An unsent count also conflicts when D&D Beyond has
  another limit for it, or none (`Remote::moved_limit`). The question shows the DM's own number (`1 left`) beside
  the sheet's (`2 of 4 left`). Of the slot levels it names each one that the choice settles: another count, or a
  count that the DM set against another limit. The list of unsent changes does the same, and names every level
  after an Undo, until the next read. Only the choice sets the count against the new limit. When Splat itself wrote
  the new maximum HP, it asks nothing. The HP that are gone stay gone, as on the sheet (29 of 30 is 34 of 35), also
  through a lower maximum that goes away again (12 of 30 is 0 of 10, then 12 of 30). A character at 0 stays at 0 and
  keeps the death saves (0 of 30 is 0 of 35), unless the lower maximum alone took the HP to 0 (`AtZero`). Splat
  writes no HP when the sheet has the right number already: 30 gone of 10 is 0, and still 0 when D&D Beyond takes
  the modifier away. A heal or damage on D&D Beyond itself counts. A maximum that changes on
  D&D Beyond itself does what the sheet says (`CombatSync::follow_own_maximum`). A value that D&D
  Beyond sends in a wrong form has no control and is named.
- `Short rest…`, `Long rest…` and, at 0 HP, `Restore to life…` open one dialog. It names the character and says
  that D&D Beyond cannot undo it. Keep both in view while the DM corrects a value. `Cancel` comes first.
  A short rest offers Hit Dice. A restore has one button
  for 1 HP and one for full HP. Send each once. After a lost reply, tell the DM to check the sheet, and never
  repeat it.
- Keep unsent values in a local draft with their campaign and character through a stop, a sign-out, a close and
  an unlinked campaign. `Unsent sheet changes` in the footer and the rail lists them with the step that each
  needs, `Open sheet`, and `Discard`, which has Undo.
- Use the run's sync words on a card that needs attention (`sync_status`).

### Party inventory

- **Party inventory** stands at the ribbon's right end, or above the list below 720 px, while the campaign is
  linked and connected. It opens beside the sheet when both fit, in place of the checks at a middle width, and in
  place of the list below 720 px. Escape and the button close it; the inventory keeps its filter, scroll and fold.
- The pane starts with its title and what the party carries (`88 stacks · 4 containers`), or `Add item` and the
  container that takes it. `Coins, moves ↗` at the end of that line goes to D&D Beyond for what Splat cannot do.
  The search and `Add item…` follow on one line, at every size.
- The list groups the stacks under **Loose items** and each container, with the count at the right. Left and
  Right fold and unfold. A filter also searches closed groups and shows each stack's place instead of the
  headings. From 760 px a group of 12 stacks or more reads down two columns (`KeyList::two_columns`).
- The active or hovered stack has a stepper in the place of its count (`stepper::resting`), so nothing moves. A
  new count goes to D&D Beyond after a short wait and gives a result with Undo. Undo refuses when the stack
  changed since then.
- `Remove…` (Delete) asks first, with **Keep the item** in focus. A stack that Splat cannot change shows its
  reason with a warning icon.
- **Add item** opens D&D Beyond's catalogue in the pane. A result shows its kind and how many copies the party
  holds. **+** on a container starts the add in it. The question has the quantity and **Put in**; containers and
  packs go in Loose items.
- A question about an add or a removal says that Splat cannot undo it. Send one change at a time. When a reply
  is lost, say that the count must be checked before another try.

## Recording and processing

One state, `sessions::clip::Clip`, says what a recording does or how it ended. The recording's row, its reader,
the banner, the rail and the session list draw their icon and words from it.

- **Consent.** `Record` and `Record again` open one popover before starting. It names the session and
  microphone, asks the DM to start only if everyone agrees, says that audio stays in Recordings until
  the separate Process decision, and gives Ctrl+Shift+R as the way to stop. `Not now` comes first and
  has the keyboard, so Enter twice on `Record` starts nothing. `Change input` opens Settings and comes
  back to the question. When another session is played, name both and offer `Record active session`
  and `Switch and record`. During a fight in it, `Pause fight` takes the place of the switch and the
  question opens again after the pause.
- When Splat cannot record, block Record with its reason and offer `Recording settings`.
- **While it records.** The Session header shows the status with the saved time, what the microphone hears and
  `Stop recording`. It names the session when another one is open. The rail shows the status and time on every
  page, and its link opens the recording's row. Ctrl+Shift+R stops from any page and moves no focus. When
  nothing records, it says so and names what a recording needs. If the session list is
  unavailable or incomplete and offers no note, give its warning and point to Session. Stopping
  waits in the background until the file is checked; a restart that waits offers `Cancel restart`.
- After a minute of silence, show `Recording silence` in warning colour with `Check mute. Speak into the mic.`
  in the Session header, the rail and the run's notice. Keep the time in the header and rail. Keep
  `Stop recording` in the header. Offer `Change input` when the recorder supports it. Clear the advice
  when sound returns. Open no banner and never restart on a change of input or sound.
- When the recorder stops saving audio, the state is `Not saving audio`. Its row, or a banner when the row is
  not on screen, says how much is kept and offers `Record again` in a new file. When the input is gone, offer
  `Choose an input`; when the session folder or the file is gone, only `Stop recording`.
- When a recorder stops by itself, keep the reason with the file in plain words, say what was kept and give the
  next step. When Splat cannot check the file, give the recording time and the actual WAV path on every page.
  Starting another recording ends the offer to record again and clears a failed start for that session.
  Keep the warning about the earlier WAV until the DM acts on that file or dismisses it.
- `Recording saved` and `Processed` leave the rail once their row is on screen. If opening that link
  finds no such recording in a complete list, retire the link and name the missing file and folder.
  A failure, a stop and a cancel
  stay until the DM acts on that recording, dismisses the message or starts its next job. An act on one
  recording ends only its own messages. If the status file cannot be saved, keep the reason on the
  row while the alert lasts. Opening a text or a marked event hides that recording’s temporary
  success. It stays in **Recent actions**. Both the processing result and its history name
  the session and recording time, including the copy number.
- Below every page, one banner holds what cannot wait: a stopped recorder or job whose row is not on screen, and
  drafts that need a choice. A cancellation or failure names the session and recording time in the
  message and the accessible names of both actions. A recording alert stays until the row shows
  its status and recovery controls. If a complete list has no such row, keep the reason, name
  the missing path and offer `Check again`. An incomplete list still offers `Retry`.
  The banner leaves the list where the DM put it. It takes at most a third of the window and then scrolls.

### Processing and results

- The Recordings panel lists the session's recordings, newest first: status, length and size, then the texts
  made from it. The row's menu has `Open audio`, `Show in folder`, `Process again…` and `Delete…`. A row whose
  audio is gone keeps its texts.
- **What leaves the computer.** Splat sends nothing before Process. Under the button, lead each line
  with the service that gets the audio or text. Show both recipients when Tab reaches the button.
  Distinguish all audio, the remaining parts and text alone. Name the raw transcript, saved first pass,
  session name, current draft notes, events and any speech prompt. Say it can take several minutes.
  `Preview notes and events` shows those words and leaves out Secrets and clues. Splat sends only
  what is still missing, and never sends audio again after a complete transcript. The row, replacement
  question and worker use the same plan. If the recording, raw transcript or first pass to send changes,
  or a different action is needed, close the old question. Check the plan again before sending. Read all
  parts from one open WAV and stop before the next upload if the file changes. A missing key, model or
  address blocks the button. Its link opens the service details as needed and focuses the field in view.
  When the draft uses another service, focus the service choice and keep the draft.
- Processing shows one line with its step and `Cancel`. One recording is processed at a time.
  On the first run, `Continue processing` adds the missing parts. In a partial raw transcript, give the
  part count and the same reason as the row when processing must wait. If the raw transcript
  cannot be read or its part counts are invalid, name the file and ask for a repair before asking
  for service keys. Continue keeps hand-written properties, comments and corrections. Each new
  time starts on its own line. After each part is saved, update the open raw transcript, its
  count and Find together. Keep the current part, scroll position and current match.
  If Find had no matches, make the first new match ready for **Go to match**.
  During a replacement, closing stops the job. The prompt says the saved summary and checked transcript
  stay, the first pass may have changed and `Process again…` is in the menu.
  If the replacement fails or the DM cancels it, explain even away from Session that `Continue processing` asks
  before repeating both text passes from the raw transcript.
- `Process again…` asks first, starts from the raw transcript, and says what it replaces and where the old files
  go. Name the recording by date, time and copy number in the question. Show the destination and
  `Preview notes and events` once. Bring the question and both choices
  into view with the keyboard on `Not now`. A result file that changed on disk stays and is named.
- **Delete.** Name the audio and texts that go, and say that the Timeline stays as it is. With no Trash on the
  disk, say that the files go for good. Delete only files that still hold what the DM saw, and name each file
  that stays.
- When the list cannot be read whole, name the folder, offer `Retry` and show the rows that Splat could read.
- **Marked events.** `Events marked in this recording` lists the events that the transcript suggests. The add
  button puts one on the Timeline of the recorded session, with Undo; the row then says `On the Timeline` and
  where. The time link names and opens the summary or transcript that supplied the marker.
  When the Timeline or the text changed since, say so and add
  nothing.
- **Results.** The row links the summary and the best transcript so far. `Working files` holds the others: what the
  check changed, the first pass and the raw transcript.
- **Reading.** A result opens in place of the list, with `All recordings` as the way back. One control changes
  between the summary, the transcript, what the check changed, the first pass and the raw transcript, and
  keeps the time of the part. Earlier and Later step through the parts. Find (Ctrl+F) searches all parts. The
  summary offers `Add to notes`. Say that the text was written automatically and needs a check against the DM's
  memory. When a job ends with a warning, name the recording and ask the DM to check the warning
  before using the result. Show the row’s warning, such as a length cutoff, above each result and outside
  Find. Leave the generated summary preface out of both the reader and Find. Keep it in the copy
  added to notes. While that recording is processing, show `Processing` and block `Add to notes`. When the job
  ends, even after a failure, refresh its open result near the same time. When the DM returns to another
  result, restore its own time even if the parts changed. If the open result is gone, show its row.
  Keep other recordings’ places. Check the summary again before adding it.

## Settings

Settings has two tabs, **Campaigns and account** and **Recording and processing**. See [How settings
apply](#how-settings-apply) for saving.

### Campaigns

- From two reader measures of width, the campaigns and the account stand side by side, each with its own scroll
  and footer. Below that, they stand in one column, campaigns first. The state of the campaigns lock shows its
  reason under the heading.
- A row gives the campaign's name, `Current` or `Open`, the path of its folder and its link to D&D Beyond. A
  missing folder says so. Until the campaign file gives a reliable link, show `Link unknown`
  and withhold link choices in both Settings and Link and folder. Add the folder to names that repeat.
  The row's menu, also on a right-click, has the rest: `Rename…`, `Clean up archives…`, `Open folder`, `Copy path` and `Remove from Splat`. While the campaigns
  are locked, the menu opens and only the acts that change something wait.
- **Add campaign.** `Add campaign…` in the header opens the form and moves the keyboard to it. The order is
  name, folder, what Splat does with the folder, then `Cancel` and `Create campaign`. Splat reads a typed folder
  when the DM leaves the field or presses Enter, and says `Splat will make this folder.`, `Splat will use this
  folder and add Campaign.md.` or `This folder has a campaign: X.` Then the button says `Open campaign`
  (`AddAction`). A folder without a campaign gives its name to a form that has none. That name is selected, so
  the DM can type over it, and another folder gives another name. One press reads the folder and makes the
  campaign. It never opens a campaign when the DM asked to make one: a click does the act that the button had
  when the mouse went down. The line about the folder keeps its room when it has no words, so no button moves
  then. A name in use gives a warning and no lock. A folder that copies a known campaign offers `Add as a new
  campaign`. Before changing any file, check that the copy holds only the campaign the DM chose and that
  the session and run folders stay inside the copy without symbolic links. If a check fails, name the file
  or setting and keep the form open. Save the copy’s new IDs and links together with its registration.
  If `Undo add campaign` cannot save settings, keep the copy open with its new IDs and let the DM retry.
  If sync empties a second campaign file that Add has seen, protect its
  folder until the other campaign moves out, an ordinary note replaces the file or the window closes.
  Keep that protection when the DM chooses another folder, discards the form or starts a D&D Beyond
  import. An empty file alone does not identify a campaign. `Cancel` closes an empty form. After
  `Discard`, `Undo clear` brings back the name and folder. It starts no copy.
- **The first campaign.** Before it, the rail marks Campaign while the welcome form is on screen.
  Back and Forward keep the page the DM asked for. Each page that needs a campaign shows one start page without a page header:
  `Welcome to Splat`, what Splat is for, and the form without `Cancel`. The form asks for a name only. `Folder`
  comes with the first letter of the name, or with a folder that the DM chose. Three other ways in stand below
  it, one on a line: `Open an existing folder…`, `Look at the Library first` and `Connect to D&D Beyond…`. When
  there are campaigns and none is open, the page lists them, and a press opens one.
- **The next steps.** `Create campaign` opens the DM screen, which has the
  [first steps](#the-first-steps) of the campaign.
- **Rename…** in the row's menu makes the name a field in its place (`campaign_list::name`). Enter or a press
  outside saves it, Escape keeps the old name, and the result has Undo. A name that another program gave stays: the field says so,
  and only the next Enter takes its place. Tab or a press outside leaves the choice open.
- **A moved folder.** When the old file name is gone, show `Checking folder…` until the first check
  finishes. If a file needs repair, name its current path in the error, even when it changed
  while Splat was open. A failed check keeps the last good name, link and file copy. While the folder or its
  campaign file is missing, the row, Link and folder and Packages offer `Choose the new folder…`.
  The status and the reason that blocks Rename use the last file name Splat read. With no known
  name, show `Campaign file missing`. If a note uses the restore path, name it and ask the DM to
  move or rename that note before restoring the file.
  Keep that choice available during later checks and when a plain note has the old name. If another
  note cannot be parsed and the campaign file is missing, name the note on Packages and offer
  `Try again` with the folder choice. Wait for a clear check before offering to write a file. Splat
  takes only a folder that holds this campaign. A refusal in Packages opens Link and folder.
  Show the chosen path, the reason and how to find the right folder beside the picker. A successful
  read of that campaign ends the refusal, even when another app restored the file. Cancelling
  the picker leaves the DM on the same tab.
- **Add from D&D Beyond** lists the account's campaigns once connected. A linked one opens its campaign; another
  offers `Add…`, and `Link to <campaign>` while the open campaign has no link.
  Refresh keeps the local edits and updates the destination in `Open and link`. After a local edit,
  `Discard` replaces `Cancel`. `Undo clear import` restores that campaign’s name and folder without submitting.
  Escape keeps each edited import with its remote campaign. Show its local name and `Resume…` on that row.
  When the list is folded, the Settings header offers the way back to the unsaved imports.
- An added copy, a removal and a discarded form each have their own Undo. `Remove from Splat` changes only the
  registration and keeps the folder. Undo is refused when the settings file or the folder no longer allows it,
  and it follows the campaign lock.
- **Archives.** Count spare copies in the background. Show the count older than 90 days, else 30, else 7, with
  `Clean up…`. The dialog names the folder, has the ages 7, 30, 90 and 365 days, lists the files, and says
  whether they go to the Trash or for good. `Keep the archives` comes first. The result names each file that
  could not go.

### Account

- Sign-in is optional, and the help says so. `Connect…` gives way to the form under the status. It has a masked cookie
  field, how to find the cookie, what Splat does with it and `Remember my D&D Beyond sign-in on this computer`,
  off at first. The steps to the cookie are open when no sign-in is saved. `Cancel` and `Connect` stand at the
  text edge under the reason. `Cancel` closes the form and clears the paste.
  When you open the form with `Connect…`, Escape returns to that button.
- If a sign-in expires, `Connect` can retry it. The field stays empty until the DM pastes
  a new cookie. Only that paste has a **Show** button. Clearing or undoing the paste brings
  back the option to retry. Cancel and a successful sign-in clear both values.
- `Settings::status` gives the one state for this page and the rail. A failed sign-in says so with its reason
  and keeps the form. The rail leaves that out while this page shows it. If a renewal outlasts the old
  sign-in, both places say `Not connected` until the answer comes back.
- Ask before a sign-in replaces or removes a saved one, and before `Disconnect`. The safe choice comes first.
- When the system's key store refuses a save or a removal, say what may still be stored and offer `Try again`.
- **About Splat** gives the version, `Keys` (F1), `Report a problem`, which opens the issue page, and
  `Copy system details`. Splat sends nothing itself. After a press on `Report a problem`, one line gives the
  address with `Copy address`, for a computer where no browser opened. The line goes with the page or the panel.

### Recording services

- The save row stands above the scroll with one line:
  `Splat sends nothing until you choose Process. Save settings includes any keys you paste.`
- **Recording** has the input, `Refresh` and `Check input`, which listens for two seconds and keeps no audio.
  Name inputs with one description by their device. Say which recorders Splat can use when none is there. A new
  input applies to the next recording. While recording, say beside `Check input` that the DM must stop
  before testing or switching the input.
- **Speech service** and **Transcript and summary** each have a service, an address, a model and a key, side by
  side when both columns fit. For a known service, **Address and model** starts closed and shows the
  host and model. For Codex, **Model** shows the model alone. The section opens for **Another service**
  or a missing required address or model.
  Keep the address and model of each service while the DM changes the choice. A
  field that processing needs says so below itself. Repeat the instruction in the footer only
  while the field and its warning are out of view or the section is closed.
- **Keys.** Keep one key for each purpose, service and address in the system's key store, never in the settings
  file. A key is never sent to another service or address; say which one it is for. The masked field takes a new
  key. **Show** reveals only that paste. Each button names its service field for screen readers.
  The line under the key says what is saved. `Needed before you can process a recording.` stands under a
  key that is missing, and not again at the end of the page. Ask before a saved key is replaced or removed, before a change
  of service drops a pasted key, and before Discard drops one. A key that could not be saved lasts until Splat
  closes; offer `Try again` and warn before closing.
- **Saved keys** lists the keys of other services with `Remove key`. Never show a key.
- **Transcript and summary instructions** holds one text for each pass. `Use Splat’s own instructions` puts back
  the default, with Undo. It is open at first where it has its own column, and closed under the services.
- When the settings file changed outside Splat, a clean form follows it. Under unsaved changes offer
  `Compare changes`, `Keep mine` and `Use the file’s words`. For a file that cannot be read offer
  `Read it again` and `Replace it with these settings`, and for a file that is gone `Make it again`. Keep the
  fields that Splat does not know.

### This computer

The group stands under the account, above About Splat. **Text and display** has two settings that apply at
once and are kept on this computer.

- **Text size** is 100%, 115%, 130% or 150%. Ctrl+= and Ctrl+- step through the sizes, and Ctrl+0 goes back to
  100%. On a canvas these keys zoom the board, and in a note outside a tile Ctrl+0 makes the line plain text. The whole window grows with the text, so every size, space and
  control comes from the same tokens and a line keeps its shape. Layouts follow the room that is left. Splat
  never leaves less room than the smallest window has: in a small window the text grows as far as that allows,
  and the line under the setting gives the size in use. A larger window then uses the size that the DM chose.
- **Scrolling speed** of a touchpad. Rows below it let the DM try the speed.

Under **Files**, `Reload from disk` reads the list of
campaigns, the open campaign and the packages again. It is never blocked and drafts stay. If the first
read could not find the session folder, retry when the DM returns to the window, reloads or presses
`Try again` in Packages. If the repaired file has no session folder setting, prepare `Sessions`
without changing the file. A folder that the DM chose may be offline. Wait for it or a corrected
setting. Keep any folder the DM typed in the field. The line under `Reload from disk`
says one fact: `Splat read the files again.`, or why the notes could not be read. A bad file is named at its
own place: the row of its campaign, the Campaign page or the Library. While something holds the open
campaign, Splat reads the name of each campaign but not the list. The line then says so, gives the reason
while it holds and asks the DM to reload again. The line goes when the DM leaves the tab or opens another
campaign.

## Icons

Icons are Phosphor Regular (MIT), from the bundled font (`assets/fonts/Phosphor-Regular.ttf`). `.gitignore`
forbids committed images, so icons are glyphs or drawn shapes. The code points live in `design::icons`,
which `gui::icons` re-exports, so a state method can name its icon. A name says what the icon means
(`icons::RUN`, `icons::WARN`); `icons::phosphor` holds the marks that the kit draws. To add a glyph, look up
its code point in the font and write its Phosphor name beside it. Never pass a raw symbol as widget text
(`raw-symbol`). Icons support words. An icon replaces words only when its meaning is universal, and then has
an accessible name and a tooltip.

## Tests

- `design::tokens` tests WCAG contrast over the token pairs. A `gui::theme` test keeps the GPUI values equal
  to the tokens.
- The design lint (`src/design/lint.rs`) reads the tokens of each shipped Rust file, not its tests, and
  holds the rules that neither a type nor Clippy can hold: how a page looks, which part draws it, the
  keyboard, the words the DM reads, state and time, and files. Each rule there has its fix, and lines that
  it must find and must let through. `src/design/lint_allowlist.txt` holds the counts that are decisions,
  with their reasons: more fails, and fewer asks to lower the count.
- `clippy.toml` lists the calls that a shared part replaces, and the raw file writes. `check` runs Clippy
  with `-D warnings`, so a new call outside its owner fails. A function that must call one has
  `#[allow(clippy::disallowed_methods, reason = "...")]` on the innermost function, and the lint counts it
  (`ban-allow`). An allow on a file, a module, an `impl` or a trait always fails (`ban-allow-wide`), outside
  tests.
- A write or a remove in a campaign folder goes through `splat_campaign::file_batch` with the bytes that
  Splat read, or through `file_batch::owned` for a file with no person's words. `raw-write` finds the raw
  calls under any `allow`.
- The GUI tests (`devenv shell -- gui-test`, [Development](development.md#gui-tests)) drive each page
  through the harness and write captures. The [kit gallery](development.md#kit-gallery) shows controls and
  a list with its editor. No test compares the captures: look at each capture that a change can affect, at each
  size it is taken.
- An app control or text over a scroll bar or a column splitter is an app fault, because the press there
  belongs to the bar or splitter. Fix the clearance; no review may accept it.
