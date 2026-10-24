#!/usr/bin/env python3
"""Fail-closed structural, pagination, and text QA for the rendered report."""

import json
import argparse
from pathlib import Path
import re
import subprocess
import zipfile
from xml.etree import ElementTree as ET

ROOT = Path(__file__).resolve().parents[3]
parser = argparse.ArgumentParser()
parser.add_argument("--variant", choices=("internal", "submission"), required=True)
args = parser.parse_args()
DOCX = ROOT / f"docs/report/out/SQRing_Project_Report_{args.variant}.docx"
PDF = ROOT / f"docs/report/out/render-{args.variant}/SQRing_Project_Report_{args.variant}.pdf"
PAGE_MAP = ROOT / f"docs/report/out/page-map-{args.variant}.json"
SOURCE = ROOT / "docs/report/build/report-source.md"
METADATA = ROOT / "docs/report/build/report-metadata.json"
NS = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}

with zipfile.ZipFile(DOCX) as archive:
    document = ET.fromstring(archive.read("word/document.xml"))
    styles = ET.fromstring(archive.read("word/styles.xml"))
    headers = [name for name in archive.namelist() if re.fullmatch(r"word/header\d+\.xml", name)]
    footers = [name for name in archive.namelist() if re.fullmatch(r"word/footer\d+\.xml", name)]

sections = document.findall(".//w:sectPr", NS)
assert len(sections) == 2, f"expected front and body sections, got {len(sections)}"
for section in sections:
    assert section.find("w:pgBorders", NS) is not None, "page-border missing from a section"
    size = section.find("w:pgSz", NS)
    assert size is not None
    width = int(size.attrib[f"{{{NS['w']}}}w"])
    height = int(size.attrib[f"{{{NS['w']}}}h"])
    assert abs(width - 11909) <= 2 and abs(height - 16834) <= 2, (width, height)
assert headers and footers, "body header/footer missing"
normal = [style for style in styles.findall("w:style", NS)
          if style.attrib.get(f"{{{NS['w']}}}styleId") == "Normal"]
assert len(normal) == 1
font = normal[0].find("w:rPr/w:rFonts", NS)
assert font is not None and font.attrib.get(f"{{{NS['w']}}}ascii") == "Times New Roman"
size = normal[0].find("w:rPr/w:sz", NS)
spacing = normal[0].find("w:pPr/w:spacing", NS)
alignment = normal[0].find("w:pPr/w:jc", NS)
assert size is not None and size.attrib.get(f"{{{NS['w']}}}val") == "24", "normal text is not 12 pt"
assert spacing is not None and spacing.attrib.get(f"{{{NS['w']}}}line") == "360", "normal spacing is not 1.5"
assert alignment is not None and alignment.attrib.get(f"{{{NS['w']}}}val") == "both", "normal text is not justified"

info = subprocess.check_output(["pdfinfo", str(PDF)], text=True)
assert "Page size:       595.304 x 841.89 pts (A4)" in info, "PDF is not A4"
raw = subprocess.check_output(["pdftotext", "-layout", str(PDF), "-"], text=True)
pages = [page for page in raw.split("\f") if page.strip()]
mapping = json.loads(PAGE_MAP.read_text())
assert len(pages) >= 7
front = next(i for i, p in enumerate(pages) if re.search(r"(?m)^\s*1 Introduction\s*$", p))
assert front == 8, f"expected eight front pages including lists of figures and tables, got {front}"
for i, page in enumerate(pages[:front], 1):
    assert "School of Computer Engineering KIIT Bbsr" not in page, f"footer on front page {i}"
for i, page in enumerate(pages[front:], 1):
    assert "SQRING" in page, f"body header missing on page {i}"
    assert re.search(r"School of Computer Engineering KIIT Bbsr\s+" + str(i) + r"\s*$", page), (
        f"footer/body number wrong on page {i}")
for title, body_number in mapping.items():
    expected = pages[front + body_number - 1]
    needle = title.split(":", 1)[0] if title.startswith(("Figure ", "Table ")) else title
    assert re.search(r"(?m)^\s*" + re.escape(needle) + r"(?:\s|:|$)", expected), (
        f"page-map entry differs from rendered page: {title}")
assert "—" not in pages[4] and "—" not in pages[5] and "—" not in pages[6] and "—" not in pages[7], "unresolved contents/list page marker"
pdf_text = "\n".join(pages)
for token in ("[ledger:", "[protocol:", "**", "<<<<<<<", ">>>>>>>", "/Users/", "AI-generated", "image-generated", "AI assistance disclosure"):
    assert token not in pdf_text, f"leftover markup or personal path: {token}"
if args.variant == "submission":
    assert not re.search(r"\[(?:E|P)\d+\]", pdf_text), "internal evidence tag in submission"
    assert not re.search(r"\[(?:E|P)\d+\]", pages[3]), "evidence tag in abstract"
    assert re.search(r"\[\d+\]", pdf_text), "numbered reference citations are missing"
assert "39180186860" in pdf_text and "39180186855" in pdf_text, "project-stage evidence not visible"
assert "Date: ____________________" in pdf_text, "certificate date field missing"
assert "Dr. Vijay Kumar Meena" in pdf_text, "supplied guide name missing"
for author in json.loads(METADATA.read_text())["authors"]:
    assert author["name"] in pdf_text and author["roll_number"] in pdf_text, author
assert pdf_text.count("Contribution and findings:") == 6, "expected one contribution sheet per member"
assert SOURCE.is_file()
print(f"PASS: A4; border in both sections; Times New Roman 12 pt, justified, 1.5 spacing; eight front pages")
print(f"PASS: {len(pages)} total pages, {len(pages)-front} body pages; header/footer and real page map on each body page")
print("PASS: no unrendered evidence markup, merge markers, provisional page marks, or personal absolute paths")
