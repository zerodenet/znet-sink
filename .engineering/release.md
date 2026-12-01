# Release and update standards

Read this when changing tag policy, release workflows, version manifests, package targets, signing, updater inputs, or publication gates. General test and CI policy remains in [verification](verification.md).

## Identify the release

- The tag identifies the exact source commit and intended channel. Verify branch eligibility, channel, and version/build metadata before producing artifacts. Reuse the repository's release policy and version-manifest checks rather than maintaining independent copies in each job.
- Keep RC and stable publication separate. An RC must not replace the stable latest release. A docs or implementation branch is not a release source unless the release policy explicitly permits it.

## Build, aggregate, then publish

- Build and sign each supported target independently. Parallel jobs own their target-specific artifacts only. For workflows that publish a shared updater manifest, a single finalization step must assemble and validate it after all required target artifacts are available; matrix jobs must not compete to update it.
- Before promotion, verify the manifest version, required targets, matching signed assets, and channel against the intended tag. Missing or mismatched assets leave the release in draft; never promote an incomplete release or make the updater refer to a different tag.
- Design retries around the same tag and source commit. Verify which artifacts already exist before retrying. A partial retry must not rebuild from a newer commit or replace other targets' successful outputs without an explicit recovery decision.
- Do not initiate a real publication to test a change. Use fixtures or a dry run to demonstrate that a missing target, invalid metadata, or a channel mismatch blocks promotion. Keep tokens and signing material out of logs and published artifacts.

## Evidence and current gap

Start with `pnpm test:release-version`; for updater behavior also use `pnpm test:app-update`. Run the project's stable-readiness check when changing stable promotion. State what was tested with fixtures, what was actually built or signed, and what was verified after publication.

The current workflow validates the manifest before publication. Consolidating shared-manifest assembly into one owner is a workflow change, not a guarantee provided by this document.
