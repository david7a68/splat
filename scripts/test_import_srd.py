import unittest

import import_srd as srd


def cell(left, width, text, semibold=False):
    return {'left': left, 'width': width, 'text': text, 'semibold': semibold}


def line(*cells):
    return {'cells': list(cells), 'text': ' '.join(c['text'] for c in cells)}


def fragment(left, top, text, width=40, semibold=False, gill=True, caption=False, size=14):
    return {'left': left, 'top': top, 'text': text, 'width': width, 'semibold': semibold,
            'gill': gill, 'caption': caption, 'size': size}


class PatchTests(unittest.TestCase):
    def test_patches_apply_only_on_their_own_page(self):
        self.assertEqual(srd.patched(340, 'Int 6 −2 2 Wis'), 'Int 6 −2 −2 Wis')
        self.assertEqual(srd.patched(339, 'Int 6 −2 2 Wis'), 'Int 6 −2 2 Wis')
        self.assertTrue(srd.patched(168, 'manipulating a simple tool,').endswith('a simple tool,'))
        self.assertTrue(srd.patched(168, 'telekinetic grip, such as manipulating a simple tool,').endswith('from a vial.'))


class JoinedTests(unittest.TestCase):
    def setUp(self):
        srd.ATTESTED.clear()
        srd.ATTESTED.update({'foot', 'wide', 'description', 'battle', 'field'})

    def test_printed_lines_join_without_losing_real_hyphens(self):
        cases = [
            ('word break inside a line', 'the descrip-', 'tion here', 'the description here'),
            ('word break at the end', 'this descrip-', 'tion', 'this description'),
            ('compound', 'a 5-foot-', 'wide Line', 'a 5-foot-wide Line'),
            ('compound before a number', 'ten 10-foot-by-', '10-foot panels', 'ten 10-foot-by-10-foot panels'),
            ('known split word', 'the battle-', 'field', 'the battlefield'),
        ]
        for case, before, after, expected in cases:
            with self.subTest(case=case):
                self.assertEqual(srd.joined(before, after), expected)


class AttestTests(unittest.TestCase):
    def test_halves_of_a_cut_word_are_not_words(self):
        srd.attest([{'text': 'the bat-'}, {'text': 'tlements stand'}])
        self.assertIn('stand', srd.ATTESTED)
        self.assertNotIn('bat', srd.ATTESTED)
        self.assertNotIn('tlements', srd.ATTESTED)


class TableTests(unittest.TestCase):
    def test_joined_roll_and_result_split_into_two_cells(self):
        text = srd.table_markdown([
            line(cell(103, 86, '1d100 Effect', True)),
            line(cell(103, 310, '01–20 You cast a spell originating from the chosen')),
            line(cell(152, 263, 'point of origin.')),
        ])
        self.assertIn('| 1d100 | Effect |', text)
        self.assertIn('| 01–20 | You cast a spell originating from the chosen point of origin. |', text)

    def test_repeated_header_splits_each_pair(self):
        text = srd.table_markdown([
            line(cell(100, 80, '1d100 Plane', True), cell(300, 80, '1d100 Plane', True)),
            line(cell(100, 60, '01–05 Abyss'), cell(300, 80, '55–59 Gehenna')),
        ])
        self.assertIn('| 01–05 | Abyss | 55–59 | Gehenna |', text)

    def test_a_value_with_a_unit_stays_one_cell(self):
        text = srd.table_markdown([
            line(cell(100, 50, 'Material', True), cell(300, 50, 'Duration', True)),
            line(cell(100, 50, 'Gems'), cell(300, 50, '10 minutes')),
        ])
        self.assertIn('| Gems | 10 minutes |', text)

    def test_one_fragment_with_two_sentences_fills_two_columns(self):
        text = srd.table_markdown([
            line(cell(101, 30, 'Lever', True), cell(147, 20, 'Up', True), cell(482, 37, 'Down', True)),
            line(cell(114, 7, '1'), cell(147, 659, 'Legs extend, allowing the apparatus to walk and swim. Legs retract, reducing the apparatus’s Speed and Swim')),
            line(cell(481, 306, 'Speed to 0.')),
        ])
        self.assertIn('| 1 | Legs extend, allowing the apparatus to walk and swim. | Legs retract, reducing the apparatus’s Speed and Swim Speed to 0. |', text)


class WrappedRowTests(unittest.TestCase):
    def test_a_short_gap_continues_the_row(self):
        block = [line(cell(100, 40, 'Cover', True), cell(300, 40, 'Benefit', True)),
                 line(cell(100, 40, 'Three-'), cell(300, 40, '+5 bonus')),
                 line(cell(100, 40, 'Quarters'), cell(300, 40, 'to AC'))]
        for top, row in zip((10, 32, 51), block):
            row['top'] = top
        self.assertIn('| Three-Quarters | +5 bonus to AC |', srd.table_markdown(block))

    def test_a_list_with_no_header_keeps_its_rows(self):
        block = [line(cell(100, 40, 'Attack'), cell(300, 40, 'Dodge')),
                 line(cell(100, 40, 'Dash'), cell(300, 40, 'Help'))]
        for top, row in zip((10, 29), block):
            row['top'] = top
        text = srd.table_markdown(block)
        self.assertIn('| Attack | Dodge |', text)
        self.assertIn('| Dash | Help |', text)

    def test_a_label_on_two_lines_stays_one_row(self):
        block = [line(cell(100, 80, 'Primary Ability', True), cell(246, 40, 'Wisdom')),
                 line(cell(100, 80, 'Saving Throw', True), cell(246, 90, 'Strength and Wisdom')),
                 line(cell(100, 80, 'Proficiencies', True))]
        for top, row in zip((10, 32, 48), block):
            row['top'] = top
        text = srd.table_markdown(block)
        self.assertIn('| Primary Ability | Wisdom |', text)
        self.assertIn('| Saving Throw Proficiencies | Strength and Wisdom |', text)

    def test_a_label_of_its_own_stays_a_row(self):
        label = line(cell(100, 80, 'Proficiencies', True))
        value = line(cell(100, 80, 'Saving Throw', True), cell(246, 40, 'Wisdom'))
        header = line(cell(100, 80, 'Trait', True), cell(246, 40, 'Value', True))
        rope = line(cell(100, 40, 'Rope'), cell(246, 40, '1 GP'))
        for block, tops in (([value, label], (10, 32)), ([header, rope, label], (10, 32, 48))):
            for top, row in zip(tops, block):
                row['top'] = top
            self.assertIn('| Proficiencies |  |', srd.table_markdown(block))

    def test_a_footnote_is_not_a_row(self):
        text = srd.table_markdown([
            line(cell(100, 40, 'Name', True), cell(300, 40, 'Cost', True)),
            line(cell(100, 40, 'Rope'), cell(300, 40, '1 GP')),
            line(cell(100, 300, '*Halve the cost.')),
        ])
        self.assertTrue(text.endswith('| Rope | 1 GP |\n\n*Halve the cost.'), text)

    def test_values_in_one_fragment_fill_their_columns(self):
        text = srd.table_markdown([
            line(cell(100, 20, 'Lv', True), cell(200, 20, 'A', True), cell(260, 20, 'B', True), cell(320, 20, 'C', True)),
            line(cell(100, 20, '1'), cell(200, 140, '2 — —')),
        ])
        self.assertIn('| 1 | 2 | — | — |', text)

    def test_name_and_damage_in_one_fragment_split(self):
        text = srd.table_markdown([
            line(cell(92, 40, 'Name', True), cell(206, 60, 'Damage', True), cell(323, 60, 'Mastery', True)),
            line(cell(92, 186, 'Hand Crossbow  1d6 Piercing'), cell(323, 22, 'Vex')),
        ])
        self.assertIn('| Hand Crossbow | 1d6 Piercing | Vex |', text)


class HeaderRowTests(unittest.TestCase):
    def test_headers_can_span_both_columns(self):
        for expected, cells in [
            (True, [
                cell(101, 46, 'Terrain', True), cell(204, 94, 'Maximum Pace', True), cell(343, 117, 'Encounter Distance'),
                cell(503, 70, 'Foraging DC'), cell(605, 80, 'Navigation DC'), cell(724, 60, 'Search DC'),
            ]),
            (False, [
                cell(100, 40, 'Spell', True), cell(200, 40, 'School', True), cell(300, 40, 'Special', True),
                cell(476, 70, 'Cure Wounds'), cell(600, 70, 'Abjuration'), cell(740, 7, 'C'),
            ]),
        ]:
            with self.subTest(expected=expected):
                self.assertEqual(srd.header_row(cells), expected)


class FullWidthTests(unittest.TestCase):
    def test_headers_and_captions_distinguish_full_width_tables(self):
        for right_header, caption, expected in [
            (True, False, [(599, 641)]),
            (False, False, []),
            (True, True, []),
        ]:
            with self.subTest(right_header=right_header, caption=caption):
                fragments = [
                    fragment(100, 600, 'Lever', semibold=True),
                    fragment(500, 600, 'Down', semibold=right_header),
                    fragment(100, 620, 'One'), fragment(500, 620, 'Two'),
                    fragment(100, 640, 'Three'), fragment(500, 640, 'Four'),
                ]
                if caption:
                    fragments.insert(0, fragment(500, 570, 'Levers', semibold=True, caption=True, size=16))
                self.assertEqual(srd.full_width_blocks(fragments, 445), expected)


if __name__ == '__main__':
    unittest.main()
