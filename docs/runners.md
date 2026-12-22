# Meridian runner setup

The [workflow](../.github/workflows/apple.yml) selects two repository-specific destinations. The workflow will queue while a destination is absent. Never replace a missing destination with a hosted image, except as below.

Until Ithaca is set up, the simulator job temporarily runs on GitHub-hosted `macos-15` and installs XcodeGen with Homebrew. To restore Ithaca, set its labels in `runs-on` and remove the Homebrew step.

| Job | Destination | Local prerequisites |
|---|---|---|
| Rust, WASM and connected checks | Argo ARC scale set `meridian-argo` | Linux, C linker, Python 3.11+ with venv, rustup and the repository toolchain |
| Swift package and simulator | Ithaca with labels `self-hosted`, `macOS`, `ARM64`, `meridian-ithaca` (temporarily GitHub-hosted `macos-15`) | Isolated Apple Silicon macOS, Xcode with an iOS simulator runtime, Swift 6, XcodeGen, rustup, Python 3 |

A personal repository cannot use runners merely by naming labels in another organization's pool. Leave the Atlas Apps registrations untouched. Review the [repository's runner settings](https://github.com/ajevans99/meridian/settings/actions/runners) directly.

## Isolation first

Meridian is public. Use separate disposable environments without access to production credentials, signing identities, the host Docker socket, unrelated workspaces or private services. Keep fork workflows outside this runner pool. The job conditions check repository, actor and origin for this workflow. A workflow in an untrusted branch can change its own conditions. Restrict repository Actions permissions, require review for outside contributions, and never approve arbitrary workflow code for a privileged machine. Keep the runners offline until the host boundary is safe. No access to Momentum data or signing assets is needed.

## Argo

Create a dedicated runner namespace with isolated networking and resource limits on the existing cluster. Use a repository-authorized GitHub App and provision `meridian-arc-auth` there through the cluster's secret manager. Keep app credentials out of this repository. With an existing compatible controller, install a separate scale set using [the values file](../ops/meridian-argo.values.yaml). Supply the approved chart version and a dedicated hardened image with the prerequisites. Add controller service account values for the existing installation if needed.

```sh
helm upgrade --install meridian-argo \
  oci://ghcr.io/actions/actions-runner-controller-charts/gha-runner-scale-set \
  --namespace meridian-runners --version "${ARC_VERSION:?}" \
  --values ops/meridian-argo.values.yaml \
  --set-string "template.spec.containers[0].name=runner" \
  --set-string "template.spec.containers[0].image=${MERIDIAN_RUNNER_IMAGE:?}" \
  --set-string "template.spec.containers[0].command[0]=/home/runner/run.sh"
```

The bare scale-set name is intentional. Select this pool by its exact name in GitHub Actions. See [GitHub's scale set instructions](https://docs.github.com/en/actions/how-tos/manage-runners/use-actions-runner-controller/deploy-runner-scale-sets).

## Ithaca

From the repository settings select **New self-hosted runner**, macOS and ARM64. In an isolated runner VM on Ithaca, download and verify the official package using the displayed instructions. Use a separate working directory and registration for Meridian. Add the custom label `meridian-ithaca` and retain the default labels. Prefer a disposable registration with an ephemeral VM reset after each job. Confirm simulator access from that account. Never paste a registration token into a PR, workflow or support log. See [GitHub's registration instructions](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/add-runners).

## Verify and roll back

Dispatch the workflow on reviewed main. Confirm both job logs identify the expected hosts, both checks complete and the iOS artifact is present. A queued check is insufficient evidence of runner availability. On misrouting or isolation failure, pause the workflow, drain Meridian jobs, remove only the dedicated registration and scale set, and revoke their credentials. Preserve unrelated runners. Restore service by re-registering the two scoped destinations.
