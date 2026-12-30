# Security Policy

## Supported Versions

| Version | Supported |
| ------- | --------- |
| 0.1.x   | Yes       |

## Reporting a Vulnerability

Because `ssd-cleaner-rs` performs filesystem scanning, deletion, and SQLite compaction, please report any path-traversal, reparse-point bypass, or unintended data-loss vulnerability privately:

1. **Do not** open a public issue with exploit details before a fix is available.
2. Use **GitHub Security Advisories** (**Security** -> **Advisories** -> **Report a vulnerability**) on `https://github.com/CaptAbrar/ssd-cleaner-rs`.
3. Include affected version, OS build, reproduction steps, and expected vs. actual behavior.

Maintainers aim to acknowledge valid reports within **72 hours**.
