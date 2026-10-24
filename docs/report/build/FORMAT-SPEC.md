# Stage B format specification

Reference inspected: the user-supplied `Project Report A4.pdf` (28 A4 pages). Its cover has a centered title, names table, guide line, KIIT logo, school/location/date, and heavy outer border. Front pages follow certificate, acknowledgements, abstract, contents, and list of figures. Body pages have a right-aligned title/header rule and school/footer page number. The report uses these layout cues only. The user request controls text, border placement, typography, chapter order, and current SQRing content.

- Paper: A4 portrait, Times New Roman 12 pt for running text, justified, 1.5 line spacing. Headings may be larger; tables/captions use readable secondary sizing.
- Border: black page border on every page, including front matter; keep body text within its padding.
- Front matter: separate cover, certificate, acknowledgements, abstract/keywords, contents with verified page numbers, and list of figures. No visible header/footer. The six supplied author identities and Dr. Vijay Kumar Meena as guide are populated; unknown signatory, policy, and Turnitin fields are yellow-highlighted placeholders. Signature lines remain blank.
- Body: new section, page numbering restarts at 1, header `SQRING` right aligned with rule, footer `School of Computer Engineering KIIT Bbsr` plus page number. Each numbered chapter starts on a fresh page.
- Chapters: six numbered chapters in the requested order, followed by References, Appendices A/B, one contribution sheet per supplied author, and a Turnitin-report placeholder.
- Tables: explicit widths/borders, repeated header where useful, and `cantSplit` on short rows. Conceptual diagrams are image-generated and visually checked in a monochrome style; empirical plots come from `scripts/generate-report-figures.py` and tracked raw sources. Captions and accompanying text name the platform and qualification.
- Contents: generated from actual PDF page placement, rebuilt until chapter/section page numbers stabilize. No manually guessed page numbers.
- Source/outputs: `docs/report/build/report-source.md`, `docs/report/build/build_report.py`, and `docs/report/figures/` are versionable. `docs/report/out/` holds the generated DOCX, PDF, and QA renders and is ignored.
