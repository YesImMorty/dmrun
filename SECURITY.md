# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in DMRun (server runtime, BYOND protocol parser/bridge, Web/Native client, Studio control plane, or Serverless Hub), please report it privately using **GitHub Security Advisories** ("Report a vulnerability" on the repository's Security tab) rather than opening a public issue.

Please include:

- Affected component and version/commit
- Steps to reproduce or a minimal proof-of-concept `.dme`/request
- Potential impact and any suggested remediation

We will acknowledge reports promptly and coordinate a fix before public disclosure.

## Security Boundaries & Hardening Notes

- **Resource Isolation**: `/rsc/`, `/rgba/`, and `/meta/` serve only allowlisted media types (icons, images, sounds, fonts) inside the game root; config files, database credentials, and savefiles are never exposed over HTTP.
- **BYOND Hub Authentication**: When a world sets `/client/authenticate = 1`, non-guest native connections verify against `hub.byond.com:6001` and fail closed on verification error.
- **Offline Ed25519 Passports (`dmrp1`)**: Game servers verify Hub passports locally using the configured Ed25519 public key (`DMRUN_HUB_PUBLIC_KEY`). Voluntary community mirrors cannot forge player identities.
- **Signed Release Manifests (`dmrrel1`)**: The native desktop auto-updater verifies Ed25519 signatures on third-party mirrors and validates SHA-256 digests before applying installers or binary delta patches.
- **Admin & Metrics Endpoints**: Always configure `DMRUN_ADMIN_TOKEN` and `DMRUN_METRICS_TOKEN`, bind admin/Studio listeners to loopback or private networks behind TLS, and strip untrusted entries from `config/admins.txt` before exposing a world publicly.
