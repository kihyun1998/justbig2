# Release

How a version reaches crates.io.

- A pushed tag matching `v*` runs `.github/workflows/release.yml`, which
  publishes with crates.io trusted publishing: `rust-lang/crates-io-auth-action`
  trades the job's GitHub OIDC token for a crates.io token that lasts 30
  minutes and is revoked when the job ends. No API token is stored in the
  repository.
- crates.io accepts that token only where the crate's trusted publisher
  settings name this repository, the workflow file `release.yml` and the
  environment `release`. Renaming the file or the environment breaks
  publishing until the crates.io settings are changed to match.
- The workflow is the example from crates.io's trusted publishing docs
  (read 2026-12-02 from `svelte/src/routes/docs/trusted-publishing/+page.svelte`
  in rust-lang/crates.io), with the job's environment kept.
- Trusted publishing needs the crate to exist on crates.io already; justbig2
  has since 2026-03-19 (`created_at` in the crates.io API).
