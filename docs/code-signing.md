# Code signing with SignPath Foundation

SignPath Foundation signs open-source releases for free. Releases are built by GitHub Actions (`.github/workflows/release.yml`), which sends the program and then the installer to SignPath for signing once the settings below exist. Until then the workflow builds unsigned installers.

## What is already in place

- MIT licence, public repository, documented download (the README and each release).
- README sections that SignPath requires: **Code signing policy** (roles and the SignPath wording) and **Privacy**.
- The exe carries product name and version metadata ("Budgie", the `Cargo.toml` version), and the installer does too.
- The workflow runs only on GitHub-hosted runners and uses the official `signpath/github-action-submit-signing-request` action.
- Uninstall through Windows Settings → Apps.

## Steps that need the owner's account

1. **Apply** at https://signpath.org/apply with the repository link (https://github.com/austrooper/Budgie) and the release page (https://github.com/austrooper/Budgie/releases/latest).
2. When approved, in the SignPath web app:
   - Turn on **multi-factor authentication** (required for every team member).
   - Add the predefined **GitHub.com** trusted build system and link it to the Budgie project.
   - Create two **artifact configurations** in the project, with slugs `exe` and `installer`. Each signs one Authenticode PE file inside the zip GitHub uploads, for example:
     ```xml
     <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
       <zip-file>
         <pe-file path="*.exe">
           <authenticode-sign/>
         </pe-file>
       </zip-file>
     </artifact-configuration>
     ```
   - Note the **organisation ID**, **project slug** and **signing policy slug** (usually `release-signing`), and create an **API token** for a submitter user.
3. In GitHub, repository **Settings → Secrets and variables → Actions**:
   - Secret `SIGNPATH_API_TOKEN`: the API token.
   - Variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_POLICY_SLUG`.
4. Release as usual. Each signing request waits for an approver to approve it in SignPath, and then the signed installer is attached to the release.
