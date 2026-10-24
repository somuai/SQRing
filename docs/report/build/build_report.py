#!/usr/bin/env python3
"""Build the KIIT-style SQRing DOCX from tagged Markdown source.

Run with the bundled Codex Python runtime. Pass --page-map after the first PDF
render to replace provisional contents/list-of-figures page numbers.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess

from docx import Document
from docx.enum.section import WD_SECTION_START
from docx.enum.table import WD_CELL_VERTICAL_ALIGNMENT, WD_TABLE_ALIGNMENT
from docx.enum.text import WD_ALIGN_PARAGRAPH, WD_TAB_ALIGNMENT
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Inches, Pt, RGBColor
from PIL import Image

ROOT = Path(__file__).resolve().parents[3]
HERE = Path(__file__).resolve().parent
SOURCE = HERE / "report-source.md"
OUT = ROOT / "docs/report/out/SQRing_Project_Report.docx"
LOGO = HERE / "assets/kiit-logo.png"
METADATA = HERE / "report-metadata.json"
# Supplied student signatures are kept in the ignored output tree, not in Git.
SIGNATURES = ROOT / "docs/report/out/signatures"
STUDENT_SIGNATURES = {
    "Soumyajit Ghosh": "soumyajit.png",
    "Swaraj Namdeo": "swaraj.png",
    "Dhruv Saxena": "dhruv.png",
    "Himanshu Kumar Gupta": "himanshu.jpg",
    "Arryansh Vashistha": "arryansh.png",
}
TAG = re.compile(r"\[(ledger|protocol): ([^\]]+)\]")
PLACEHOLDER = re.compile(r"(\[[A-Z][A-Z0-9_ ]+\])")
MD_LINK = re.compile(r"\[([^\]]+)\]\(([^)]+)\)")
VARIANT = "internal"
FIGURES: list[str] = []
TABLES: list[str] = []
CHAPTER = "A"
FIGURE_N = 0
TABLE_N = 0
CONTENTS: list[str] = []

TABLE_CAPTIONS = {
    ("3", 1): "Project stages, current status, and evidence",
    ("3", 2): "Functional and non-functional requirements with verification",
    ("3", 3): "Threat model, controls, and residual limits",
    ("4", 1): "Toolchain versions and evaluation environments",
    ("4", 2): "Historical preflight cost by record count",
    ("4", 3): "Incremental preflight and write latency",
    ("4", 4): "Recovery observations under distinct fixtures",
    ("4", 5): "Verification outcomes and execution scope",
    ("4", 6): "Registered decision gates and observed status",
    ("4", 7): "Exploratory Mac A/A variation across the three permitted attempts",
    ("4", 8): "Dense, lexical, and hybrid retrieval at k equals 20",
    ("4", 9): "Retrieval metrics by method and cutoff with bootstrap intervals",
    ("4", 10): "Paired hybrid-minus-dense retrieval differences",
    ("4", 11): "HNSW recall for synthetic and cached real vectors",
    ("4", 12): "Five hosted-runner soak observations",
    ("4", 13): "RESP p99.9 observations by backend and workload",
    ("4", 14): "Negative io_uring optimization decisions",
    ("4", 15): "Demonstration scenarios and evidence status",
    ("A", 1): "Evidence provenance by claims-ledger row, artifact, and source commit",
}


def table_caption(chapter: str, number: int, fallback: str) -> str:
    title = TABLE_CAPTIONS.get((chapter, number), fallback)
    return f"Table {chapter}.{number}: {title}"


def xml(tag: str, attrs: dict[str, str] | None = None) -> OxmlElement:
    elem = OxmlElement(tag)
    for key, value in (attrs or {}).items():
        elem.set(qn(key), value)
    return elem


def page_border(section) -> None:
    props = section._sectPr
    old = props.find(qn("w:pgBorders"))
    if old is not None:
        props.remove(old)
    border = xml("w:pgBorders", {"w:offsetFrom": "page", "w:display": "allPages"})
    for edge in ("top", "left", "bottom", "right"):
        border.append(xml(f"w:{edge}", {"w:val": "single", "w:sz": "20", "w:space": "26", "w:color": "000000"}))
    props.append(border)


def line_border(paragraph, edge: str) -> None:
    props = paragraph._p.get_or_add_pPr()
    borders = props.find(qn("w:pBdr"))
    if borders is None:
        borders = xml("w:pBdr")
        props.append(borders)
    borders.append(xml(f"w:{edge}", {"w:val": "single", "w:sz": "8", "w:space": "6", "w:color": "000000"}))


def set_cell_border(cell) -> None:
    tc_pr = cell._tc.get_or_add_tcPr()
    borders = tc_pr.find(qn("w:tcBorders"))
    if borders is None:
        borders = xml("w:tcBorders")
        tc_pr.append(borders)
    for edge in ("top", "left", "bottom", "right"):
        borders.append(xml(f"w:{edge}", {"w:val": "single", "w:sz": "5", "w:color": "BFC4C8"}))


def shade(cell, fill: str) -> None:
    tc_pr = cell._tc.get_or_add_tcPr()
    tc_pr.append(xml("w:shd", {"w:fill": fill}))


def cant_split(row) -> None:
    row._tr.get_or_add_trPr().append(xml("w:cantSplit"))


def repeat_header(row) -> None:
    row._tr.get_or_add_trPr().append(xml("w:tblHeader", {"w:val": "true"}))


def page_number(paragraph) -> None:
    paragraph.add_run("  ")
    run = paragraph.add_run()
    run._r.append(xml("w:fldChar", {"w:fldCharType": "begin"}))
    run._r.append(xml("w:instrText", {"xml:space": "preserve"}))
    run._r[-1].text = " PAGE "
    run._r.append(xml("w:fldChar", {"w:fldCharType": "end"}))


def configure_document(doc: Document) -> None:
    normal = doc.styles["Normal"]
    normal.font.name = "Times New Roman"
    normal.font.size = Pt(12)
    normal.font.color.rgb = RGBColor(0, 0, 0)
    def force_font(style) -> None:
        rpr = style._element.get_or_add_rPr()
        fonts = rpr.rFonts
        if fonts is None:
            fonts = xml("w:rFonts")
            rpr.insert(0, fonts)
        for name in ("asciiTheme", "hAnsiTheme", "eastAsiaTheme", "cstheme"):
            fonts.attrib.pop(qn(f"w:{name}"), None)
        for name in ("ascii", "hAnsi", "eastAsia", "cs"):
            fonts.set(qn(f"w:{name}"), "Times New Roman")
    force_font(normal)
    normal.paragraph_format.line_spacing = 1.5
    normal.paragraph_format.space_after = Pt(7)
    normal.paragraph_format.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
    normal.paragraph_format.widow_control = True
    for name, size, before, after in (("Title", 20, 0, 12), ("Heading 1", 16, 16, 10),
                                       ("Heading 2", 14, 13, 7), ("Heading 3", 12.5, 10, 5)):
        style = doc.styles[name]
        style.font.name = "Times New Roman"
        style.font.size = Pt(size)
        style.font.bold = True
        style.font.color.rgb = RGBColor(0, 0, 0)
        force_font(style)
        style.paragraph_format.space_before = Pt(before)
        style.paragraph_format.space_after = Pt(after)
        style.paragraph_format.keep_with_next = True
        style.paragraph_format.line_spacing = 1.15
        if name == "Title":
            title_border = style._element.get_or_add_pPr().find(qn("w:pBdr"))
            if title_border is not None:
                title_border.getparent().remove(title_border)
    caption = doc.styles["Caption"]
    caption.font.name = "Times New Roman"
    caption.font.size = Pt(9.5)
    caption.font.color.rgb = RGBColor(0, 0, 0)
    force_font(caption)
    for section in doc.sections:
        section.page_width = Inches(8.27)
        section.page_height = Inches(11.69)
        section.top_margin = Inches(0.96)
        section.bottom_margin = Inches(0.91)
        section.left_margin = Inches(0.91)
        section.right_margin = Inches(0.91)
        section.header_distance = Inches(0.54)
        section.footer_distance = Inches(0.54)
        page_border(section)


def add_text(paragraph, raw: str, evidence: dict[tuple[str, str], str]) -> None:
    tags = TAG.findall(raw)
    plain = TAG.sub("", raw).strip()
    plain = MD_LINK.sub(lambda m: m.group(1), plain)
    plain = plain.replace("**", "").replace("`", "")
    paragraph.add_run(plain)
    if tags and VARIANT == "internal":
        cite = " ".join(f"({evidence[(kind, pointer)]})" for kind, pointer in tags)
        run = paragraph.add_run(" " + cite)
        run.font.size = Pt(8)
        run.font.color.rgb = RGBColor(80, 80, 80)


def evidence_index(text: str) -> dict[tuple[str, str], str]:
    evidence = {}
    counts = {"ledger": 0, "protocol": 0}
    # Abstract is intentionally citation-free; neither variant allocates E1/P1 to it.
    text = re.sub(r"(?s)^## Abstract\n.*?(?=^## 1 Introduction)", "", text, flags=re.M)
    for kind, pointer in TAG.findall(text):
        key = (kind, pointer)
        if key not in evidence:
            counts[kind] += 1
            evidence[key] = ("E" if kind == "ledger" else "P") + str(counts[kind])
    return evidence


def parse_sections(source: str) -> dict[str, list[str]]:
    sections: dict[str, list[str]] = {}
    current = None
    for line in source.splitlines():
        if line.startswith("## "):
            current = line[3:].strip()
            sections[current] = []
        elif current is not None:
            sections[current].append(line)
    return sections


def body_paragraph(doc, text: str, evidence) -> None:
    p = doc.add_paragraph()
    if text.startswith("- "):
        p.style = "List Bullet"
        text = text[2:]
    elif re.match(r"^\d+\. ", text):
        p.paragraph_format.left_indent = Inches(0.22)
        p.paragraph_format.first_line_indent = Inches(-0.22)
        p.alignment = WD_ALIGN_PARAGRAPH.LEFT
    add_text(p, text, evidence)


def make_table(doc, rows: list[str], evidence, title: str) -> None:
    global TABLE_N
    TABLE_N += 1
    caption_text = table_caption(CHAPTER, TABLE_N, title)
    TABLES.append(caption_text)
    caption = doc.add_paragraph(style="Caption")
    caption.paragraph_format.keep_with_next = True
    add_text(caption, caption_text, evidence)
    cells = [[part.strip() for part in line.strip().strip("|").split("|")] for line in rows]
    if len(cells) < 3:
        return
    cells = [cells[0], *cells[2:]]  # drop Markdown separator
    ncols = len(cells[0])
    table = doc.add_table(rows=0, cols=ncols)
    table.alignment = WD_TABLE_ALIGNMENT.CENTER
    table.autofit = False
    table.style = "Table Grid"
    width = 6.42
    if ncols == 4:
        widths = (1.66, 1.16, 1.16, 2.44)
    elif ncols == 3:
        widths = (2.56, 2.48, 1.38) if CHAPTER == "A" else (2.36, 1.30, 2.76)
    else:
        widths = tuple(width / ncols for _ in range(ncols))
    for i, row in enumerate(cells):
        if len(row) != ncols:
            raise ValueError(f"table row has {len(row)} cells; expected {ncols}: {row}")
        tr = table.add_row()
        cant_split(tr)
        if i == 0:
            repeat_header(tr)
        for j, value in enumerate(row):
            cell = tr.cells[j]
            cell.width = Inches(widths[j])
            cell.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.CENTER
            set_cell_border(cell)
            if i == 0:
                shade(cell, "E9EDF0")
            p = cell.paragraphs[0]
            p.alignment = WD_ALIGN_PARAGRAPH.LEFT
            p.paragraph_format.space_after = Pt(2)
            p.paragraph_format.space_before = Pt(2)
            p.paragraph_format.line_spacing = 1.05
            add_text(p, value, evidence)
            for run in p.runs:
                run.font.name = "Times New Roman"
                run.font.size = Pt(9 if ncols >= 4 else 9.5)
                if i == 0:
                    run.font.bold = True
    doc.add_paragraph().paragraph_format.space_after = Pt(1)


def add_figure(doc, image_line: str, evidence) -> str:
    global FIGURE_N
    match = re.fullmatch(r"!\[([^\]]+)\]\(([^)]+)\)", image_line)
    if not match:
        raise ValueError(f"invalid figure line: {image_line}")
    caption, relative = match.groups()
    image = (HERE / relative).resolve()
    if not image.is_file():
        raise FileNotFoundError(image)
    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_before = Pt(8)
    p.paragraph_format.keep_with_next = True
    with Image.open(image) as bitmap:
        width = min(5.80, 4.50 * bitmap.width / bitmap.height)
    p.add_run().add_picture(str(image), width=Inches(width))
    cp = doc.add_paragraph(style="Caption")
    cp.alignment = WD_ALIGN_PARAGRAPH.CENTER
    cp.paragraph_format.space_after = Pt(10)
    cp.paragraph_format.keep_together = True
    FIGURE_N += 1
    numbered = f"Figure {CHAPTER}.{FIGURE_N}: {caption}"
    add_text(cp, numbered, evidence)
    FIGURES.append(numbered)
    return numbered


def render_lines(doc, lines: list[str], evidence) -> list[str]:
    figures = []
    i = 0
    paragraph_buffer: list[str] = []
    current_heading = "Report evidence"

    def flush():
        if paragraph_buffer:
            body_paragraph(doc, " ".join(paragraph_buffer), evidence)
            paragraph_buffer.clear()

    while i < len(lines):
        line = lines[i].strip()
        if not line:
            flush()
            i += 1
            continue
        if line.startswith("### ") or line.startswith("#### "):
            flush()
            depth = 2 if line.startswith("### ") else 3
            heading = line.split(" ", 1)[1]
            current_heading = re.sub(r"^\d+(?:\.\d+)*\s+", "", heading)
            doc.add_heading(heading, level=depth)
            i += 1
            continue
        if line.startswith("|"):
            flush()
            block = []
            while i < len(lines) and lines[i].lstrip().startswith("|"):
                block.append(lines[i])
                i += 1
            make_table(doc, block, evidence, current_heading)
            continue
        if line.startswith("!["):
            flush()
            figures.append(add_figure(doc, line, evidence))
            i += 1
            continue
        if line.startswith("- ") or re.match(r"^\d+\. ", line):
            flush()
            body_paragraph(doc, line, evidence)
            i += 1
            continue
        paragraph_buffer.append(line)
        i += 1
    flush()
    return figures


def centered(doc, text: str, size: int = 12, bold: bool = False, before: int = 0, after: int = 0) -> None:
    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.paragraph_format.space_before = Pt(before)
    p.paragraph_format.space_after = Pt(after)
    r = p.add_run(text)
    r.font.name = "Times New Roman"
    r.font.size = Pt(size)
    r.font.bold = bold


def new_front_page(doc, title: str) -> None:
    doc.add_page_break()
    p = doc.add_paragraph(style="Title")
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    p.add_run(title)


def student_signature(paragraph, name: str, width: float = 1.6) -> bool:
    filename = STUDENT_SIGNATURES.get(name)
    if not filename or not (SIGNATURES / filename).is_file():
        return False
    paragraph.add_run().add_picture(str(SIGNATURES / filename), width=Inches(width))
    return True


def front_matter(doc, abstract_lines, evidence, page_map, figure_titles, table_titles, authors, guide) -> None:
    centered(doc, "A PROJECT REPORT", 16, True, before=6, after=4)
    centered(doc, "on", 12, True, after=4)
    centered(doc, "SQRING", 21, True, after=18)
    centered(doc, "Submitted to", 12, True)
    centered(doc, "KIIT Deemed to be University", 16, True, after=17)
    centered(doc, "In Partial Fulfilment of the Requirement for the Award of", 12, True, after=10)
    centered(doc, "BACHELOR OF TECHNOLOGY IN", 14, True)
    centered(doc, "COMPUTER SCIENCE & ENGINEERING", 14, True, after=15)
    centered(doc, "BY", 12, True, after=6)
    author_table = doc.add_table(rows=len(authors) + 1, cols=2)
    author_table.alignment = WD_TABLE_ALIGNMENT.CENTER
    author_table.autofit = False
    author_table.columns[0].width = Inches(3.1)
    author_table.columns[1].width = Inches(2.2)
    author_table.cell(0, 0).text = "Student name"
    author_table.cell(0, 1).text = "Roll number"
    for index, author in enumerate(authors, 1):
        author_table.cell(index, 0).text = author["name"]
        author_table.cell(index, 1).text = author["roll_number"]
    for row in author_table.rows:
        for cell in row.cells:
            set_cell_border(cell)
            cell.paragraphs[0].alignment = WD_ALIGN_PARAGRAPH.CENTER
            cell.paragraphs[0].paragraph_format.space_after = Pt(0)
            for run in cell.paragraphs[0].runs:
                run.font.size = Pt(10)
    centered(doc, "UNDER THE GUIDANCE OF", 12, True, before=9)
    p = doc.add_paragraph()
    p.alignment = WD_ALIGN_PARAGRAPH.CENTER
    add_text(p, guide, evidence)
    logo = doc.add_paragraph()
    logo.alignment = WD_ALIGN_PARAGRAPH.CENTER
    logo.paragraph_format.space_before = Pt(5)
    logo.add_run().add_picture(str(LOGO), width=Inches(0.86))
    centered(doc, "SCHOOL OF COMPUTER ENGINEERING", 12, True, before=4)
    centered(doc, "KALINGA INSTITUTE OF INDUSTRIAL TECHNOLOGY", 12, True)
    centered(doc, "BHUBANESWAR, ODISHA 751024", 11, True, before=8)
    centered(doc, "October 2026", 11, True, before=6)

    new_front_page(doc, "CERTIFICATE")
    logo = doc.add_paragraph()
    logo.alignment = WD_ALIGN_PARAGRAPH.CENTER
    logo.add_run().add_picture(str(LOGO), width=Inches(0.90))
    centered(doc, "KIIT Deemed to be University", 15, True, before=12)
    centered(doc, "School of Computer Engineering · Bhubaneswar, Odisha 751024", 11, False, after=24)
    roster = ", ".join(f"{author['name']} ({author['roll_number']})" for author in authors)
    body_paragraph(doc, f"This is to certify that the project report entitled SQRING, submitted by {roster}, records work carried out for the Bachelor of Technology in Computer Science and Engineering at KIIT Deemed to be University, under the guidance of {guide}.", evidence)
    centered(doc, "Date: ____________________", 12, False, before=60)
    centered(doc, "_____________________________", 12, False, before=40)
    centered(doc, "Project Guide: " + guide, 12)
    centered(doc, "_____________________________", 12, False, before=28)
    centered(doc, "Department authority: ____________________", 12)

    new_front_page(doc, "ACKNOWLEDGEMENTS")
    body_paragraph(doc, f"We thank our project guide {guide} and the School of Computer Engineering for reviewing the project direction. We also acknowledge the maintainers of the cited open-source tools and public specifications used in the implementation and evaluation.", evidence)
    signatures = doc.add_table(rows=3, cols=2)
    signatures.autofit = False
    signatures.columns[0].width = Inches(3.05)
    signatures.columns[1].width = Inches(3.05)
    for index, author in enumerate(authors):
        cell = signatures.cell(index // 2, index % 2)
        cell.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.BOTTOM
        p = cell.paragraphs[0]
        p.alignment = WD_ALIGN_PARAGRAPH.CENTER
        p.paragraph_format.space_before = Pt(22)
        if not student_signature(p, author["name"], 1.65 if author["name"] == "Himanshu Kumar Gupta" else 1.45):
            p.add_run("________________________")
        p = cell.add_paragraph()
        p.alignment = WD_ALIGN_PARAGRAPH.CENTER
        p.paragraph_format.space_after = Pt(5)
        run = p.add_run(f"{author['name']} ({author['roll_number']})")
        run.font.size = Pt(9)

    new_front_page(doc, "ABSTRACT")
    render_lines(doc, [TAG.sub("", line) for line in abstract_lines], evidence)

    new_front_page(doc, "CONTENTS")
    toc = CONTENTS
    table = doc.add_table(rows=0, cols=2)
    table.autofit = False
    table.columns[0].width = Inches(5.55)
    table.columns[1].width = Inches(0.70)
    for heading in toc:
        row = table.add_row()
        cant_split(row)
        row.cells[0].text = heading
        row.cells[1].text = str(page_map.get(heading.strip(), "—"))
        row.cells[1].paragraphs[0].alignment = WD_ALIGN_PARAGRAPH.RIGHT
        for cell in row.cells:
            for run in cell.paragraphs[0].runs:
                run.font.name = "Times New Roman"
                run.font.size = Pt(11)

    def add_caption_index(title: str, captions: list[str]) -> None:
        index = doc.add_table(rows=0, cols=2)
        index.autofit = False
        index.columns[0].width = Inches(5.72)
        index.columns[1].width = Inches(0.48)
        for caption in captions:
            row = index.add_row()
            cant_split(row)
            row.cells[0].width = Inches(5.72)
            row.cells[1].width = Inches(0.48)
            row.cells[0].text = caption
            row.cells[1].text = str(page_map.get(caption, "—"))
            row.cells[1].paragraphs[0].alignment = WD_ALIGN_PARAGRAPH.RIGHT
            for cell in row.cells:
                cell.paragraphs[0].paragraph_format.space_after = Pt(4)
                for run in cell.paragraphs[0].runs:
                    run.font.name = "Times New Roman"
                    run.font.size = Pt(10)

    new_front_page(doc, "LIST OF FIGURES")
    add_caption_index("LIST OF FIGURES", figure_titles)
    new_front_page(doc, "LIST OF TABLES")
    add_caption_index("LIST OF TABLES", table_titles)


def enable_body_header_footer(section) -> None:
    section.header.is_linked_to_previous = False
    section.footer.is_linked_to_previous = False
    h = section.header.paragraphs[0]
    h.alignment = WD_ALIGN_PARAGRAPH.RIGHT
    h.add_run("SQRING")
    for r in h.runs:
        r.font.name = "Times New Roman"
        r.font.size = Pt(10)
    line_border(h, "bottom")
    f = section.footer.paragraphs[0]
    f.alignment = WD_ALIGN_PARAGRAPH.LEFT
    f.add_run("School of Computer Engineering KIIT Bbsr")
    f.add_run("\t")
    f.paragraph_format.tab_stops.add_tab_stop(Inches(6.35), WD_TAB_ALIGNMENT.RIGHT)
    page_number(f)
    for r in f.runs:
        r.font.name = "Times New Roman"
        r.font.size = Pt(9)
    line_border(f, "top")
    section._sectPr.append(xml("w:pgNumType", {"w:start": "1"}))


def add_section_content(doc, title, lines, evidence, first=False) -> list[str]:
    global CHAPTER, FIGURE_N, TABLE_N
    CHAPTER = title.split(" ", 1)[0] if re.match(r"^[1-6] ", title) else "A"
    FIGURE_N = TABLE_N = 0
    heading = doc.add_heading(title, level=1)
    if not first:
        heading.paragraph_format.page_break_before = True
    return render_lines(doc, lines, evidence)


def add_contributions(doc, authors, evidence) -> None:
    for index, author in enumerate(authors):
        if index == 0:
            title = doc.add_heading("Individual Contribution", level=1)
        else:
            title = doc.add_heading("Individual Contribution — " + author["name"], level=1)
        title.paragraph_format.page_break_before = True
        centered(doc, "SQRING", 14, True, before=20, after=28)
        body_paragraph(doc, f"Student: {author['name']}", evidence)
        body_paragraph(doc, f"Roll number: {author['roll_number']}", evidence)
        body_paragraph(doc, "Abstract: We developed and evaluated a bounded MCP memory and gateway layer, with explicit correctness and measurement limits.", evidence)
        body_paragraph(doc, "Contribution and findings: ______________________________________________", evidence)
        body_paragraph(doc, "Key findings: _________________________________________________________", evidence)
        centered(doc, "Supervisor signature: ______________________________", 12, False, before=32)
        signature = doc.add_paragraph()
        signature.alignment = WD_ALIGN_PARAGRAPH.CENTER
        signature.paragraph_format.space_before = Pt(55)
        if not student_signature(signature, author["name"], 1.95 if author["name"] == "Himanshu Kumar Gupta" else 1.7):
            signature.add_run("______________________________")
        centered(doc, "Student signature: " + author["name"], 12, False, before=3)
        centered(doc, "Date: ____________________", 12, False, before=22)


def catalogue(sections: dict[str, list[str]]) -> tuple[list[str], list[str]]:
    global CONTENTS
    CONTENTS = []
    figures: list[str] = []
    tables: list[str] = []
    for title, lines in sections.items():
        if re.match(r"^[1-6] ", title) or title in {"References", "Appendix A Evidence and Reproducibility", "Appendix B Pending Measurements", "Individual Contribution", "Plagiarism Report"}:
            CONTENTS.append(title)
        chapter = title.split(" ", 1)[0] if re.match(r"^[1-6] ", title) else "A"
        figure_n = table_n = 0
        heading = title
        in_table = False
        for line in lines:
            if line.startswith("### ") or line.startswith("#### "):
                heading = line.split(" ", 1)[1]
                CONTENTS.append("    " + heading)
            if line.startswith("!["):
                match = re.fullmatch(r"!\[([^\]]+)\]\(([^)]+)\)", line)
                if match:
                    figure_n += 1
                    figures.append(f"Figure {chapter}.{figure_n}: {match.group(1)}")
            if line.startswith("|") and not in_table:
                table_n += 1
                short = re.sub(r"^\d+(?:\.\d+)*\s+", "", heading)
                tables.append(table_caption(chapter, table_n, short))
            in_table = line.startswith("|")
    if VARIANT == "submission":
        tables.append(table_caption("A", 1, "Measurement provenance"))
    return figures, tables


def main() -> None:
    global VARIANT, OUT
    parser = argparse.ArgumentParser()
    parser.add_argument("--page-map", type=Path)
    parser.add_argument("--internal", action="store_true")
    parser.add_argument("--submission", action="store_true")
    args = parser.parse_args()
    if args.internal == args.submission:
        parser.error("choose exactly one of --internal or --submission")
    VARIANT = "internal" if args.internal else "submission"
    OUT = ROOT / f"docs/report/out/SQRing_Project_Report_{VARIANT}.docx"
    source = SOURCE.read_text()
    metadata = json.loads(METADATA.read_text())
    authors = metadata["authors"]
    guide = metadata["guide"]
    if len(authors) != 6 or any(not a.get("name") or not a.get("roll_number") for a in authors):
        raise ValueError("expected six supplied author names and roll numbers")
    if not guide:
        raise ValueError("guide name is required")
    sections = parse_sections(source)
    evidence = evidence_index(source)
    page_map = json.loads(args.page_map.read_text()) if args.page_map else {}
    doc = Document()
    configure_document(doc)

    figures, tables = catalogue(sections)
    front_matter(doc, sections["Abstract"], evidence, page_map, figures, tables, authors, guide)
    body = doc.add_section(WD_SECTION_START.NEW_PAGE)
    body.page_width = Inches(8.27)
    body.page_height = Inches(11.69)
    body.top_margin = Inches(0.96)
    body.bottom_margin = Inches(0.91)
    body.left_margin = Inches(0.91)
    body.right_margin = Inches(0.91)
    body.header_distance = Inches(0.54)
    body.footer_distance = Inches(0.54)
    page_border(body)
    enable_body_header_footer(body)

    chapter_titles = [title for title in sections if re.match(r"^[1-6] ", title)]
    for index, title in enumerate(chapter_titles):
        add_section_content(doc, title, sections[title], evidence, first=(index == 0))
    add_section_content(doc, "References", sections["References"], evidence)
    add_section_content(doc, "Appendix A Evidence and Reproducibility", sections["Appendix A Evidence and Reproducibility"], evidence)
    doc.add_heading("Pitch comparison", level=2)
    render_lines(doc, sections["What Changed Since the Approved Pitch"], evidence)
    if VARIANT == "internal":
        doc.add_heading("Evidence key", level=2)
        for (kind, pointer), code in evidence.items():
            p = doc.add_paragraph()
            p.paragraph_format.space_after = Pt(3)
            p.add_run(f"({code}) ").bold = True
            p.add_run(f"{kind}: {pointer}. Source: docs/claims-ledger.md" if kind == "ledger" else
                      f"{kind}: {pointer}. Source: docs/preregistration.md")
    else:
        doc.add_heading("Measurement provenance", level=2)
        claims = sorted({(kind, pointer) for kind, pointer in TAG.findall(source)})
        ledger = (ROOT / "docs/claims-ledger.md").read_text()
        rows = ["| Claims-ledger row | Artifact | Source commit |",
                "|---|---|---|"]
        for kind, pointer in claims:
            if kind != "ledger":
                continue
            line = next((line for line in ledger.splitlines() if pointer.lower() in line.lower()), "")
            artifact = re.search(r"\]\((benchmarks/[^)]+)\)", line)
            artifact_path = "docs/" + artifact.group(1) if artifact else "docs/claims-ledger.md"
            if pointer == "W3 committed-evaluator rerun":
                artifact_path = "docs/benchmarks/w3-longmemeval-macos-2026-10-16.json"
            commit = subprocess.run(["git", "log", "-1", "--format=%h", "--", artifact_path], cwd=ROOT, capture_output=True, text=True).stdout.strip() or "uncommitted"
            label = pointer.replace("Provisional ", "")
            source_commit = commit if commit and commit != "uncommitted" else "Not tracked in source history"
            rows.append("| " + label.replace("|", "/")[:96] + " | " + artifact_path.replace("|", "/") + " | " + source_commit + " |")
        make_table(doc, rows, evidence, "Measurement provenance")
        p = doc.add_paragraph(
            "Remote reachability was checked with `git branch -r --contains` on 23 October 2026. "
            "All source commits listed above are present on a remote branch except 6693e2b, "
            "which is present only in the local submission-docs history."
        )
        p.paragraph_format.space_after = Pt(6)
    add_section_content(doc, "Appendix B Pending Measurements", sections["Appendix B Pending Measurements"], evidence)
    add_contributions(doc, authors, evidence)
    add_section_content(doc, "Plagiarism Report", sections["Plagiarism Report"], evidence)

    core_props = doc.core_properties
    core_props.title = "SQRing Project Report"
    core_props.subject = "KIIT Computer Science and Engineering project report"
    core_props.author = ", ".join(author["name"] for author in authors)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    doc.save(OUT)
    print(OUT.relative_to(ROOT))
    print(f"evidence references: {len(evidence)}; body chapters: {len(chapter_titles)}; figures: {len(figures)}")


if __name__ == "__main__":
    main()
