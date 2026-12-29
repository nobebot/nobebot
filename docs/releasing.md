# Releasing NobeBot

For whoever publishes NobeBot. How the app updates itself is in the
[roadmap](roadmap.md#how-nobebot-updates-itself).

A tag such as `v0.2.0` starts `.github/workflows/release.yml`. It tests and builds NobeBot on
every system, signs the updates, and makes a **draft** with the installers, `latest.json` and
`SHA256SUMS`. Nobody sees the draft, and no app gets the update, before a person publishes it.

## The key, once

An installed NobeBot only accepts updates that were signed with one key. Everything about it is
done on your own computer, in a clone of the repository after `npm ci`.

1. **Create the key.** It asks for a password. Take a long one from your password manager.

   ```sh
   mkdir -p -m 700 ~/.tauri
   npx tauri signer generate -w ~/.tauri/nobebot.key
   ```

2. **Make the environment** `release`, which only tags such as `v0.2.0` can use. Pull requests,
   branches and other workflows never get what is in it.

   ```sh
   gh api -X PUT repos/nobebot/nobebot/environments/release -F "deployment_branch_policy[protected_branches]=false" -F "deployment_branch_policy[custom_branch_policies]=true"
   gh api -X POST repos/nobebot/nobebot/environments/release/deployment-branch-policies -f name="v*" -f type=tag
   ```

3. **Give it the key and the password.** The second command asks for the password. Do not add them
   as secrets of the whole repository.

   ```sh
   gh secret set TAURI_SIGNING_PRIVATE_KEY --env release -R nobebot/nobebot < ~/.tauri/nobebot.key
   gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --env release -R nobebot/nobebot
   gh secret list --env release -R nobebot/nobebot
   ```

4. **Keep a copy** of `~/.tauri/nobebot.key` in a place that is not this computer, such as a USB
   drive in a drawer, and the password in your password manager. GitHub never shows a secret again.
   Without the key or the password, no installed NobeBot can ever be updated, and everybody has to
   install it anew.

5. **Put the public key into the app.** Copy the one line of `~/.tauri/nobebot.key.pub` into
   `src-tauri/tauri.conf.json`, between the quotes after `"pubkey"`, and commit that. It is no
   secret. Until it is there, the workflow refuses to release anything.

The key never belongs into the repository, a chat or an issue. If somebody else may have it, remove
the secrets at once. A new key only reaches the installed copies with an update that the old key has
signed.

## Every release

1. Set the version in `package.json` and `src-tauri/Cargo.toml`, then run `npm install` and
   `cargo check` in `src-tauri`, which put it into the lock files.
2. Write in [CHANGELOG.md](../CHANGELOG.md) what is new, below a title that is only the version, such
   as `## 0.2.0`. The app shows this text before an update.
3. Bring the license texts up to date with `npm run licenses -- --rust`.
4. Merge it, and wait for a green CI on `main`. Windows only runs by hand:

   ```sh
   gh workflow run ci.yml -R nobebot/nobebot --ref main -f platforms=windows
   ```

5. Tag that commit on `main`:

   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```

6. When the workflow is done, look at the draft on the page **Releases**. Download the installers,
   compare them with `SHA256SUMS`, and try them.
7. Publish the draft as the **latest** release, and not as a pre-release. The apps read
   `releases/latest/download/latest.json`, and GitHub leaves pre-releases out there.

If something is wrong, delete the draft and the tag, and begin again. Never replace the files of a
published release. Make a new version instead. The text in the app comes from `latest.json`, so
changing the text of the release later does not change it.

## Adding macOS

The code, the package for updates and the job are there, but nobody has tried them. When the tests
pass on macOS (`-f platforms=macos` in step 4), add `macos` to `SYSTEMS` in
`.github/workflows/release.yml`, and change what the README and the CHANGELOG say. Without a
certificate from Apple, macOS warns about the app and may refuse it.
