# Security Policy

## Supported Versions

| Version | Supported |
| ------- | --------- |
| `0.2.x` | Yes       |
| `< 0.2` | No        |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via:

1. **GitHub Security Advisories** (preferred): open a draft advisory on the repository's **Security** tab.
2. **Email:** `rufatazizzade@gmail.com`

Include as much detail as possible (affected crate/version, reproduction steps, impact, and any suggested fix). You can expect an initial acknowledgment within **48 hours** and a status update as the issue is triaged and resolved.

## Scope Notes

Vector launches and communicates with a local Chromium/Chrome instance over the Chrome DevTools Protocol (CDP) and exposes a local Unix-socket daemon / `mcp-stdio` interface. Reports involving command injection, unintended filesystem access, unsafe CDP exposure, or privilege escalation are especially appreciated.
