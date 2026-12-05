# Security Policy

## Supported versions

lintlint is released from `main`. Security fixes land in the latest release
and are not backported to older tags.

| Version        | Supported |
| -------------- | --------- |
| latest release | yes       |
| older releases | no        |

## Reporting a vulnerability

Report vulnerabilities privately through the repository's **Security** tab
([privately reporting a security vulnerability](https://docs.github.com/code-security/security-advisories/guidance-on-reporting-and-writing-information-about-vulnerabilities/privately-reporting-a-security-vulnerability)).
Please do not open a public issue for a vulnerability.

Include the affected version, the scanned project layout that triggers it, and
a minimal `.lintlint.toml` when the report is about a rule. A rule that
misses a real problem (a secret scanner, an unpinned action, an untrusted
`github.event` expression) is a vulnerability report, not a feature request.

We aim to acknowledge a report within a week and to publish a fix with an
advisory once a release is ready. Please give us 90 days before disclosing
publicly, or less when a fix has shipped.

## Scope

lintlint reads repository configuration and never executes project code, so
the checks themselves are static. Reports about the checks' findings
(false positives and false negatives) belong in the issue tracker unless they
hide a security-relevant problem.
