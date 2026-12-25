### Changes

- The notices of the old names that 2.2 renamed say what is true: `[github]`, `INDUSTRY_GITHUB_APP_KEY`, `INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` are still read, and a later release ends that and says so one release ahead. Until now each notice said that 2.3 does not read them.
- `industry-workshop serve` says of `--github-api` and `--github-web` that they do nothing any more and may come out. A start that names one with an http or https URL still starts, as before.
- The settings check and the upgrade no longer say that `INDUSTRY_ADAPTER_APP_ID` takes the place of `INDUSTRY_GITHUB_APP_ID`: no release reads the app's ID from that name. Its place is `[adapter] app_id`, where an upgrade run by 2.0 or later puts it.

### Adopter action

- The old names are still read, each with a notice. Rename them now: a later release ends them and says so one release ahead. `[github]` becomes `[adapter]` in `industry.toml` and in each `factory.toml`, and the three secrets begin with `INDUSTRY_ADAPTER_`; "The app's key from 2.1" in `deploy/README.md` has the steps for the key.
