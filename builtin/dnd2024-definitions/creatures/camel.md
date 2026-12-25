---
splat_schema: 2
splat_id: e5d54ebb-04c3-5399-8918-5d36b7621f4b
splat_kind: creature
splat_key: dnd2024:creatures/camel
splat_name: Camel
splat_origin: dnd2024:reference/creature/camel
splat_sources:
- SRD 5.2.1, pp. 346, https://www.dndbeyond.com/srd
- Monster Manual (2024), p. 351, Habitat
---

# Camel


## Stat block

| Stat | Value |
| --- | --- |
| Size | Large |
| Type | Beast |
| Alignment | Unaligned |
| Armor Class | 10 |
| Hit Points | 17 (2d10 + 6) |
| Initiative | -1 (9) |
| Speed | 50 ft. |
| Challenge | 1/8 (XP 25; PB +2) |
| Senses | Darkvision 60 ft.; Passive Perception 10 |
| Languages | None |
| Habitat | Desert |

| Ability | Score | Mod | Save |
| --- | --- | --- | --- |
| Str | 15 | +2 | +2 |
| Dex | 8 | -1 | -1 |
| Con | 17 | +3 | +5 |
| Int | 2 | -4 | -4 |
| Wis | 11 | +0 | +0 |
| Cha | 5 | -3 | -3 |


## Source text

<!-- SRD page 346 -->

> [!quote]- Printed stat block (not read; edit the table above)
> Large Beast, Unaligned\
> AC 10   Initiative −1 (9)\
> HP 17 (2d10 + 6)\
> Speed 50 ft.\
> MOD SAVE MOD SAVE MOD SAVE\
> Str 15 +2 +2 Dex 8 −1 −1 Con 17 +3 +5\
> Int 2 −4 −4 Wis 11 +0 +0 Cha 5 −3 −3\
> Senses Darkvision 60 ft.; Passive Perception 10\
> Languages None\
> CR 1/8 (XP 25; PB +2)


### Actions

Bite. Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Bludgeoning damage.

Original layout: [[../../srd-5.2.1/pages/346|page 346]].







## Health

<!-- splat:values path=splat_health -->

| Field | Value |
| --- | --- |
| ` zero_hp ` | ` dnd2024:monster ` |

## Rule

<!-- splat:values path=splat_rule -->

| Field | Value |
| --- | --- |
| ` mechanic ` | ` dnd2024:creatures/camel ` |
| ` implementation ` | ` dnd2024:creature_camel ` |

### Parameters

#### Features

##### Bite

<!-- splat:yaml path=splat_rule/parameters/features/bite -->

```yaml
economy: action
operation: attack
attack:
  mode: melee
  targets:
    count: 1
    kind: creature_or_object
  supplied_attack_total: 4
  reach_ft: 5
hit:
  damage:
  - average: 4
    roll:
      count: 1
      sides: 4
      modifier: 2
    type: bludgeoning
```

#### Senses

<!-- splat:values path=splat_rule/parameters/senses -->

| Field | Value |
| --- | --- |
| ` darkvision ` | ` 60 ` |
| ` passive_perception ` | ` 10 ` |

#### Languages

<!-- splat:yaml path=splat_rule/parameters/languages -->

```yaml
speaks: []
understands: []
```
