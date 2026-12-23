# Write regression on GitHub Actions

[Write regression](../.github/workflows/write-regression.yml) runs on pushes and pull requests to
`write-develop` and `main`. Both jobs use read-only repository access. No AVEVA installation,
license, project database, or repository secret is required.

| Job | Coverage |
| --- | --- |
| Rust writer and recovery | Build the CLI binaries with `Cargo.lock`, run writer unit tests including CACHID, CLAIM, reconnect geometry and publication rollback, then exercise both CLIs, database creation with the tracked APS fixture and invalid recovery reports. |
| Windows evidence and recovery checks | Run both Python discovery suites for G1, X5, recovery and evidence handling, the PowerShell runtime controls, and the status matrix. |

## Run locally

Use the sibling checkout described in [Building](../README.md#building). The workflow pins
`happyrust/e3d-attlib` to the tested commit. When upgrading it, update the checkout ref and
validate the lockfile together. From the repository root, run the Rust job with Cargo and Python 3.

```sh
cargo build --locked --bins
python3 -B tools/ci/write_tests.py rust
```

Run the evidence job on Windows with Python 3.12 or newer and PowerShell 7. Use an isolated,
writable non-system drive for the checkout, temporary files and caches. Set `TEMP`, `TMP` and
`TMPDIR` to the same private test directory before running these commands.

```powershell
python -s -B tools/ci/write_tests.py evidence
pwsh -NoProfile -File tools/e3d/test_write_runtime_evidence.ps1
pwsh -NoProfile -File tools/mission/status-matrix.ps1
```

The runner rejects an empty suite, test failure, or a fixture skip in a selected test. External
AMS allocation, spatial decoder, preview rollback, interruption and AMS0001 parity cases are
listed explicitly in [the runner](../tools/ci/write_tests.py). The full project tests, TTY
captures, and two native G1 environments still require independent inputs. A green hosted
run does not confer [native write acceptance](evidence/2026-12-22-g1-recording.md).
