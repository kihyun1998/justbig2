# thegraph build

## What this project is

A pure Rust JBIG2 (ITU T.88) image decoder with `no_std` support.

## References

| Source | Informs | Reached by | Binding |
|---|---|---|---|
| ITU-T T.88 (JBIG2) | how it works | the 08/2018 text at the git-ignored `vendor/t88.pdf`, raw; ITU's direct PDF link fails, so it comes from the free `T-REC-T.88-201808-I!!SOFT-ZST-E` zip on the edition's page, which also holds the conformance data kept in `vendor/t88-conformance/` | binding |
| jbig2dec | not read | not read while #12 is open: modules ported from it are being reimplemented from T.88 alone, so no run, worker or review reads its source | — |
