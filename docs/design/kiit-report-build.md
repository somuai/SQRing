# KIIT project report build design

The report will be generated from a repo-relative Markdown source and the committed claims ledger/artifacts. A Python DOCX builder will apply the user's KIIT layout, insert tables and figures from verified source data, and generate a PDF through LibreOffice. A separate QA script will inspect page counts, headings, borders, number tags, paths, and rendered pages. Source and build scripts are versionable; output DOCX/PDF and rendered QA images stay ignored.

The supplied sample PDF is a **format reference only**. Its cover composition, logo placement, certificate/acknowledgement order, contents, body heading and footer are useful; its text, student identities, signatures, numerical claims, and cited standards are not reusable. Where the task's explicit format differs from the sample, follow the task: in particular, apply a thick border to every page, use A4/Times New Roman 12/1.5 spacing, and start each chapter on a new page.

Alternatives considered: editing the sample PDF (rejected because text and pagination would be brittle and could retain another project's content); a hand-edited Word report (rejected because numerical traceability and contents pagination could drift); or rendering the existing draft directly (rejected because its status language includes stale statements and its chapter order does not match the requested structure). The chosen Markdown-to-DOCX build keeps claims reviewable and supports deterministic regeneration.

Unknown names, roll numbers, guide details, and university policy are highlighted placeholders. Quantitative results remain qualified by platform, fixture, and protocol. The generator does not insert a result unless its source text includes a ledger tag. A numeric QA pass checks available raw artifacts; it reports remaining manual checks without filling gaps by inference.

## 2026-10-21 roster and illustration amendment

The owner supplied six names and roll numbers. Keep them in one report metadata file and use that roster for the cover, certificate, acknowledgements, and one contribution sheet per member. A name does not establish a contribution, so each sheet keeps a highlighted contribution placeholder and blank signature lines. The guide and institutional signatory are still unknown. "Use Turnitin" identifies the intended similarity-check route, but does not supply a Turnitin report or KIIT's AI-writing disclosure policy; those remain explicit placeholders.

The owner asked that conceptual illustrations be made with image generation, not drawing code. Use three image-generated, visually checked conceptual figures in a restrained grayscale palette: system flow, technology layers, and architecture. Label them illustrative, never measured. Quantitative plots are a different class of figure: generate them deterministically from committed raw evidence with a subdued grayscale/navy palette, and verify every plotted value. An image model must not draw data charts. The extracted KIIT logo is a source asset, not a generated image. Alternatives rejected: fabricating a similarity percentage or member tasks, and using an image model to render numbers.

The owner supplied a screenshot of the original idea-submission email dated before the build. Its text proposes an MCP-native server with a Redis/Dragonfly plain-KV backend, a thread-per-core crash-safe native memory layer, and `io_uring` as a route to lower overhead. The screenshot establishes the submitted idea and shows illustrative diagrams, but does not itself show the professor's approval or prove a speed result. The report may compare the proposal to implementation while keeping approval status explicit. Do not reproduce the email screenshot or its potentially third-party diagrams in the submitted report.

## 2026-10-21 guide-name amendment

The owner supplied the guide name Dr. Vijay Kumar Meena. Store the exact supplied name in report metadata and render it consistently on the cover, certificate, and acknowledgements. Do not infer a department, institutional title, signature, or approval from the name alone. The certificate remains a draft until the institution and signatories confirm it.
