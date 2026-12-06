# Code signing (not set up yet)

Releases are currently **unsigned**, so Windows SmartScreen shows "Windows
protected your PC" on first run. Signing needs a certificate that Windows
trusts; a self-signed certificate does not help. Two practical routes:

## Option A: SignPath Foundation (free for open source)

1. Apply at <https://signpath.org> with the public repo
   `github.com/jewangyu/splitpad`. They require an OSI-approved licence
   (GPL-3.0 qualifies), a public build from source, and releases built by CI.
2. Once accepted, install the SignPath GitHub app and add the
   `signpath/github-action-submit-signing-request` step to
   `.github/workflows/build.yml` after `cargo build --release`, signing
   `target/release/splitpad.exe` before it's attached to the release.
3. Signed releases show "SignPath Foundation" as publisher. SmartScreen
   reputation still builds up over the first downloads.

## Option B: Azure Trusted Signing (about US$10/month)

1. Create a Trusted Signing account and certificate profile in Azure (needs
   identity validation of you as an individual or organisation).
2. Add an Azure service principal's credentials as GitHub secrets.
3. Add the `azure/trusted-signing-action` step after `cargo build --release`.

Either way, the only change in this repo is one extra workflow step; nothing
in the code needs to change.
