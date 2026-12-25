# Reverse proxy addresses for login throttling

When the CMS is behind a reverse proxy, pass a `--trusted-proxy` CIDR
for each proxy network authorized to forward client addresses.

```sh
cms --db cms.db serve --trusted-proxy 127.0.0.1/32 --trusted-proxy ::1/128
```

Without this setting, the CMS counts login failures by the TCP peer.
With an allowlist, a trusted peer can supply `X-Forwarded-For`.
The CMS walks the address chain from right to left, skipping trusted
proxy addresses. It uses the first client address outside the allowlist.
Malformed headers and chains without a client address fall back to the
TCP peer. Configure each trusted proxy to append its observed peer and
limit the allowlist to proxy addresses under your control.

This changes only the address key used for login throttling. The
configured origin still controls the origin guard and secure cookies.
