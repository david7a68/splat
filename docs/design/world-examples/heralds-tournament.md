# Example: the Heralds of the End Tournament

This is the acceptance test for part 3 of [World and house rules](../world-and-house-rules.md). The trackers
slice between fights reads it: a unit test (`src/trackers.rs`) and the `trackers` visual scenario load this note
as it is written here. To use it, put the properties below at the top of the vault's `Tournament.md` and the Splat
data callout at its end. The note's own text stays between them. Each bell rolls the Rival Track once for each
rival (`for:`).

Times, bells and rewards come from `Undercroft.md` and `Tournament.md`. Those notes are early drafts, so tune the
numbers there and here together.

````markdown
---
splat_schema: 2
splat_id: <a new UUID>
splat_kind: rule
splat_name: Tournament
---


> [!note]- Splat data (edit in Splat)
> <!-- splat:yaml path=splat_members -->
> 
> ```yaml
> trackers:
>   race_clock:
>     name: Elapsed race time
>     start: 0
>     goal: 120
>     pin: true
>     quick:
>     - label: Enter room
>       add: 10
>     - label: Cistern or Sands
>       add: 20
>     - label: Reach Kitchens seal
>       add: 10
>     - label: Alcove rest
>       add: 10
>     - label: Fight minute
>       add: 1
>     - label: Collect soul
>       changes:
>       - add: 10
>       - tracker: souls
>         add: 1
>     marks:
>     - at: 20
>       say: Bell. A Brown Bear enters the Pit. Announce the standings. Roll each rival. Check d6 for wandering.
>       tables:
>       - table: rival_track
>         for:
>         - Old Guard
>         - Keyring
>         - Convicts
>       - wander_early
>     - at: 40
>       say: Bell. The Cistern floods. Announce the standings. Roll each rival. Check d6 for wandering.
>       tables:
>       - table: rival_track
>         for:
>         - Old Guard
>         - Keyring
>         - Convicts
>       - wander_middle
>     - at: 60
>       say: Bell. The Sands turn to mire. A Dire Wolf enters the Pit. Announce the standings. Roll each rival. Check d6 for wandering.
>       tables:
>       - table: rival_track
>         for:
>         - Old Guard
>         - Keyring
>         - Convicts
>       - wander_middle
>     - at: 80
>       say: Bell. The Prison floods, and anyone caged drowns. Announce the standings. Roll each rival. Check d6 for wandering.
>       tables:
>       - table: rival_track
>         for:
>         - Old Guard
>         - Keyring
>         - Convicts
>       - wander_late
>     - at: 100
>       say: Bell. The Pit overflows. Steam fills the Kitchens. An Owlbear enters the Ring. Announce the standings. Roll each rival. Check d6 for wandering.
>       tables:
>       - table: rival_track
>         for:
>         - Old Guard
>         - Keyring
>         - Convicts
>       - wander_late
>     - at: 120
>       say: Everything floods. Any team still inside is out of the race.
>   favor:
>     name: Crowd Favor
>     start: 0
>     min: 0
>     pin: true
>     quick:
>     - label: Crowd loves it
>       add: 1
>     - label: Throw a gift
>       add: -1
>       table: gifts
>   souls:
>     name: Souls in the jar
>     start: 0
>     min: 0
>     pin: true
>   seals:
>     name: Seals
>     per:
>     - Party
>     - Old Guard
>     - Keyring
>     - Convicts
>     start: 0
>     min: 0
>     pin: true
>     quick:
>     - label: Take seal
>       add: 1
>     - label: Lose seal
>       add: -1
>     marks:
>     - at: 1
>       say: First seal. The party reaches level 2. A rival uses its 1-2 seals group.
>     - at: 3
>       say: Third seal. The party reaches level 3. A rival uses its 3 seals group.
>   members:
>     name: Team members left
>     per:
>     - Old Guard
>     - Keyring
>     - Convicts
>     start: 3
>     min: 0
>     quick:
>     - label: Lose member
>       add: -1
>   activation:
>     name: Practice Ring activation
>     start: 0
>     goal: 30
>     quick:
>     - label: Touch controls
>       add: 1d6
>     - label: Missed twice or Ring reset
>       set: 0
>     marks:
>     - at: 30
>       say: Warning round. It opens on the operator's next turn. Fire on the surge line.
> ```
> 
> <!-- splat:yaml path=splat_rule -->
> 
> ```yaml
> mechanic: heralds:tournament
> mode: augment
> implementation: splat:house_rules
> parameters: {}
> ```
````

## Markers for `Undercroft Tables.md`

Put each marker directly above its table. The note needs no frontmatter.

| Table | Marker |
|---|---|
| Rival Track | `<!-- splat:rolls key=rival_track dice=1d6 -->` |
| Wandering, 0:00 to 0:39 | `<!-- splat:rolls key=wander_early dice=1d8 -->` |
| Wandering, 0:40 to 1:19 | `<!-- splat:rolls key=wander_middle dice=1d8 -->` |
| Wandering, 1:20 and later | `<!-- splat:rolls key=wander_late dice=1d8 -->` |
| Caches | `<!-- splat:rolls key=caches dice=1d8 -->` |
| Fallen Rivals | `<!-- splat:rolls key=fallen_rivals dice=1d6 -->` |
| Gifts | `<!-- splat:rolls key=gifts dice=1d6 -->` |

Change the Rival Track's `2 to 5` to `2–5`.

## Other setup

- In `Campaign.md`, add the note to the in-play list, or turn it on in **Campaign → Rules and runs**.

  ```yaml
  splat_in_play:
    - {id: <the same UUID>}
  ```

- Rival arrivals use the existing files in `Encounter Groups/`.

## What this leaves to the DM

- The map, the flood's effects, and who is standing where.
- The final sum: elapsed time − 15 × souls (up to 5) − 5 × Favor.
- Player levels in D&D Beyond.
- Note lines: seal sources on `seals`, "Coming for the party" on a rival, and the operator on `activation`.
- First roll a d6 to check for wandering, with the run's dice control or on the table. If a wandering encounter occurs, roll a separate d8 on the wandering table for that time.
- A rival whose team is out stays in the list. Its `members` value shows 0.
