# Editorial API

Provision users locally with `user create -username USER -role ROLE` and a UTF-8 password on stdin. The accepted roles are `editor`, `publisher`, and `administrator`. Use a non-echoing terminal prompt or a protected secret input. For example, in Bash:

```sh
read -r -s -p 'Password: ' cms_password
printf '\n'
printf '%s\n' "$cms_password" | CMS -db cms.db user create -username reporter -role editor
unset cms_password
```

Replace `CMS` with the executable for this repository. Use `user disable -username USER` to disable an account and revoke its active sessions.

## Session and roles

Mutations require an `Origin` header matching the configured origin. Local loopback serving accepts the corresponding loopback or localhost origin by default. For browsers connecting through an HTTPS reverse proxy, pass `serve -origin https://cms.example.com` using the actual browser origin. Omit the trailing slash. The proxy must terminate TLS.

Successful login sets an HttpOnly, SameSite=Strict cookie scoped to the API for up to 12 hours. An HTTPS origin adds the Secure flag. Login attempts are limited to five per source IP per minute per server process. Behind a reverse proxy, the source address is the proxy connection. API responses containing session or draft data use `Cache-Control: no-store`.

Editor, Publisher and Administrator can create, read and edit shared drafts. Only Publisher and Administrator can publish through HTTP. The local publication CLI runs with the operator's filesystem privileges.

## Endpoints

Send `Content-Type: application/json` for requests with a body. Article endpoints use the article slug as their path identifier.

| Method and path | JSON request | Success |
| --- | --- | --- |
| POST `/api/v1/auth/login` | `username`, `password` | 200 with account and session cookie |
| GET `/api/v1/auth/me` | | 200 with current account |
| POST `/api/v1/auth/logout` | | 204 with session cookie expired |
| POST `/api/v1/articles` | `slug`, `title`, `body` | 201 with article slug |
| GET `/api/v1/articles/{slug}` | | 200 with article revision history and draft/public revision IDs |
| GET `/api/v1/articles/{slug}/revisions` | | 200 with the same revision history |
| PUT `/api/v1/articles/{slug}/draft` | `title`, `body`, `version` | 204 |
| POST `/api/v1/articles/{slug}/publish` | `revision`, `version` | 204 |

Save and publish requests use the `lock_version` from the history as `version`. Publish also requires the reviewed `draft_revision_id` as `revision`. Unauthorized sessions receive 401, insufficient permissions or an invalid origin receive 403, and an obsolete version or revision receives 409. Repeating an already applied publish with the same version and revision returns 204 and retains its original publication event.

Back up existing SQLite data before upgrading. Step up to schema v3 with an upgraded binary on a copy. This schema adds users and sessions and records the authenticated actor on HTTP publication events.
