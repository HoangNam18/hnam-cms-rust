# Deployment security

Treat the operator, the host, and the service account as trusted. The public
site exposes published revisions. Signed-in editorial users share access to
drafts. Filesystem access to SQLite gives access to all revisions, account
records, and publication state, so an HTTP role does not constrain a local
operator.

## Application controls

| Boundary | Current behavior |
| --- | --- |
| Accounts | Operators provision accounts through the CLI. Passwords use salted Argon2id. Use separate accounts and grant Editor when publication rights are unnecessary. |
| Sessions | The browser receives an HttpOnly, SameSite=Strict cookie scoped to `/api/v1` for up to 12 hours. The server stores a token digest. The cookie is Secure when the configured browser origin uses HTTPS. Logout revokes the current session. |
| Browser writes | Mutating editorial API requests require the configured browser origin. Use the exact external HTTPS origin with no trailing slash. |
| Publication | Publish, unpublish, schedule, and cancel require Publisher or Administrator through HTTP. The worker rechecks the scheduled actor and revision before changing public state. |
| Private previews | The API requires a session and serves preview HTML with `Cache-Control: no-store` and `X-Robots-Tag: noindex`. Its sandboxed Content Security Policy blocks scripts and restricts framing to the same origin. |
| Sign-in throttling | Each process tracks failed or in-flight checks by peer IP. When all connections come through a proxy, this limit is shared by clients behind it. Apply separate proxy-level limits for your deployment. |

## Operator checklist

- Terminate TLS at a trusted reverse proxy and keep the CMS listener on
  loopback when the proxy runs on the same host. Configure `serve --origin
  https://cms.example.org` and confirm the browser receives a Secure cookie.
  Keep proxy caching disabled for editorial API responses.
- Run the service with a dedicated account. Keep the SQLite directory private
  to that identity and restrict its database, journals, and WAL files. On
  Unix, use a directory mode of 0700 and a service umask of 0077. Apply
  equivalent permissions to the worker and maintenance processes.
- Store snapshots and SQLite backups in access-controlled storage. The
  database includes unpublished content and authentication records. Encrypt
  sensitive backups at rest and test recovery on a separate copy. Keep
  cookies and authentication data out of support reports and proxy logs.
- Disable a suspected account using `hnam-cms-rust --db /path/to/cms.db user disable
  --username USER` under the deployment's service identity. This removes all of
  that account's sessions. Review publication and withdrawal history and check
  scheduled jobs before restoring editorial access with a new account.

See [the editorial API guide](editorial-api.md) and the
[OWASP session management guidance](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html).
