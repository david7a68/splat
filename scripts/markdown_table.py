"""Lay out Markdown tables whose cells are already escaped."""


def render_table(headers, rows):
    def line(cells):
        return '| ' + ' | '.join(cells) + ' |\n'

    return line(headers) + line(['---'] * len(headers)) + ''.join(map(line, rows))
