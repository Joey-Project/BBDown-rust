---
id: 20261130-extensionless-ai-subtitle-json-01a0dd39
title: Recognize extensionless Bilibili AI subtitle JSON
status: completed
created: 2026-11-30
updated: 2026-11-30
branch: codex/extensionless-ai-subtitle-json
pr:
supersedes: []
superseded_by:
---

# Recognize extensionless Bilibili AI subtitle JSON

## Summary

- Recognize extensionless subtitle URLs on Bilibili's official AI subtitle CDN route as JSON.
- Use the same classification when a previously saved download plan marks an official
  extensionless AI subtitle as unknown. The downloader saves the original JSON payload with a
  `.json` suffix.
- Document the existing `download --only subtitle --subtitle-ai only-ai` command in both languages.

## Evidence

- `just ci` passed, including 1,075 workspace tests with four ignored, 215 overlapping standalone
  CLI integration tests, and the core publish dry run.
- A live plan for `BV1LwyLzAE9x` identified its extensionless Chinese AI track as JSON.
  The CLI `only-ai` path used local metadata fixtures and fetched the actual subtitle from
  the official CDN without credentials. It saved one `.json` file with 416 timed cues.
- [Quick Start](../../../quick-start.md) and [快速开始](../../../quick-start.zh-CN.md).
