# Security policy

## Supported versions

SENTRI is pre-1.0: only the latest version on `main` receives fixes.

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately through
[GitHub's private vulnerability reporting](https://github.com/HustavoJhon/sentri/security/advisories/new)
with:

- what an attacker can do and under which conditions;
- steps or a proof of concept to reproduce it;
- the affected version (`sentri --version`) and platform.

You will get an answer as soon as possible, and credit in the release notes
if you want it. Please give a reasonable time to publish a fix before
disclosing the problem.

## Scope

Of special interest: outbound requests that escape the SSRF protections,
content from sources that gets executed or breaks the terminal, and tokens
(GitHub, Google) that end up outside the system keyring.

How SENTRI handles untrusted content and secrets is described in
[docs/security.md](docs/security.md) and [docs/privacy.md](docs/privacy.md).
