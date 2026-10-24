# SQRing report QA — 2026-10-23

The single source `build/report-source.md` produces an internal evidence-tagged version and a submission version with numbered bibliography citations. The generated DOCX and PDF files are under ignored `docs/report/out/` and were not committed or pushed.

Both rendered variants are 49 A4 pages: eight front pages and 41 numbered body pages. They have numbered figures and tables, Lists of Figures and Tables, subsection entries in the contents, the KIIT logo on the certificate, and six contribution sheets. The report uses “Bachelor of Technology,” as confirmed by the author. Quantitative charts are generated from repository artifacts by `scripts/generate-report-figures.py`.

## Automated checks

- `qa_report.py --variant submission` and `--variant internal` passed: A4, borders, Times New Roman 12 pt, 1.5 spacing, front/body page structure, header/footer, page map, visible Table 3.1 evidence, numbered citations in the submission PDF, and no internal tags in its abstract or body.
- `scripts/check-report-claims.py` passed: 311 ledger/protocol tags resolve; local links and selected W3, HNSW, and preflight table values match source artifacts. This check does not validate every prose number.
- Reference URL check on 23 October 2026: 24 of 25 URLs returned HTTP 200; the Robertson–Zaragoza DOI publisher route returned HTTP 403 to the automated request. Its DOI landing metadata was confirmed, and the DOI remains in References.
- `git branch -r --contains` check: all source commits in Table A.1 are remotely reachable except `6693e2b`, which is local-only on `submission-docs`.
- Visual review covered all 49 pages in each rendered variant. The redacted terminal capture set was not embedded because it still requires team review.

## Required final review

- Complete the certificate date and authority, six member-contribution statements, and official Turnitin record. The approved-pitch reply is not in the current evidence set. Signature lines remain unsigned.
- Manually reconcile recovery and checkpoint figures across their differently sampled diagnostic runs, the historical Goal 11 and Goal 12 numbers, all five soak observations, and prose percentages. Use `docs/report/MANUAL-NUMERIC-REVIEW.md` and the claims ledger; do not collapse unstable recovery observations into one number.
- Confirm the institution's exact authorship and Turnitin requirements; “use Turnitin” is not a confirmed similarity score.
- Three exploratory Mac A/A attempts failed the eight-CV gate, so W2 never ran and is not measurable on this host under this procedure. The registered W2/T9 Linux performance tests and final real screen recording remain pending. CI correctness on `224e3262aa8fa383e7169bd293b2c3b8699af3c8` does not establish performance.
- Rebuild and recheck the final PDF after certificate date/authority, member-contribution text, and similarity report values are finalized, because replacing those fields can change pagination.
