---
id: 20261216-c11e75
title: GitHub security alerts
status: active
created: 2026-12-16
updated: 2026-12-16
branch: codex/security-alerts
pr:
supersedes: []
superseded_by:
---

# GitHub security alerts

## Current State

- Release verification, promotion, and artifact builds disable GitHub Actions cache access. Source builds can select a checkout ref, so the workflows use cache-service permissions to block restores and saves. This covers CodeQL alerts 1–6 and the standalone artifact workflow.
- The Web cookie refresh challenge uses `rsa` 0.10.0, the fixed version for CVE-2023-49092. It uses the existing Bilibili public key and RSA-OAEP with SHA-256. [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2023-0071.html) · [Dependabot alert 6](https://github.com/Joey-Project/BBDown-rust/security/dependabot/6)
- The argument flagged by CodeQL alert 7 is the public TV application signing constant. MD5 generates the `sign` field required by the Bilibili TV playurl protocol. The alert was dismissed as a false positive for that argument. [CodeQL alert 7](https://github.com/Joey-Project/BBDown-rust/security/code-scanning/7)

## Next Steps

- Check the Dependabot state and the next default-branch CodeQL scan after the fixes land. The current CodeQL cache query infers write access from the trigger and does not evaluate `cache-mode`. Record the enforced cache policy on each remaining cache alert if the new scan still reports it. [GitHub cache access](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#cache-mode) · [CodeQL cache permission model](https://github.com/github/codeql/blob/main/actions/ql/lib/codeql/actions/security/CachePoisoningQuery.qll#L43-L60)
