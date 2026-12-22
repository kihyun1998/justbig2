# thegraph build

## What this project is

A pure Rust JBIG2 (ITU T.88) image decoder with `no_std` support.

## References

| Source | Informs | Reached by | Binding |
|---|---|---|---|
| ITU-T T.88 (JBIG2) | how it works | the 08/2018 text at the git-ignored `vendor/t88.pdf`, raw; ITU's direct PDF link fails, so it comes from the free `T-REC-T.88-201808-I!!SOFT-ZST-E` zip on the edition's page, which also holds the conformance data kept in `vendor/t88-conformance/` | binding |
| ITU-T T.6 (MMR) | how MMR coding works (T.88 6.2.6 defers to it) | the 11/1988 text at the git-ignored `vendor/t6.pdf`, from the `T-REC-T.6-198811-I` page; ITU's PDF link answers "Request Rejected" to a plain `curl`, and gives the PDF with a browser User-Agent, the edition page as Referer and that page's cookies | binding |
| ITU-T T.4 | the definitions of a0, a1, a2, b1 and b2 in words, and the same code tables as T.6 | the 07/2003 text at the git-ignored `vendor/t4.pdf`, from the `T-REC-T.4-200307-I` page, reached as T.6 is | binding |
| ISO 32000-1:2008 (PDF 1.7) | what JBIG2 data in a PDF holds and leaves out (7.4.7) | Adobe's free edition, <https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf>, raw, by a plain `curl` (22 MB) | binding |
| jbig2dec | how another decoder renders a stream: its decoded pages may be compared with ours; where the two differ, T.88 decides | its binary only; its source is not read by any run, worker or review (it is AGPL, this crate MIT OR Apache-2.0) | not binding |
