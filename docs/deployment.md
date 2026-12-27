# Deployment settings reference

Build the Rust executable as described in the [README](../README.md).

## Run behind an HTTPS reverse proxy

This example runs the CMS on `127.0.0.1:8098` and exposes it at
`https://cms.example.org`. Replace the example hostname everywhere, including
the `--origin` value. The origin is the browser-facing scheme and host, with a
port if needed and no path. The CMS uses it for editorial origin validation
and HTTPS session cookies. Bind only to loopback when the proxy is on the
same machine.

### systemd service

Install the executable as `/usr/local/bin/hnam-cms`, owned by root and
executable, then install this unit as `/etc/systemd/system/hnam-cms.service`.

```ini
[Unit]
Description=HNAM CMS
After=network.target

[Service]
Type=simple
ExecStart=/usr/local/bin/hnam-cms --db /var/lib/hnam-cms/cms.db serve --addr 127.0.0.1:8098 --origin https://cms.example.org
DynamicUser=yes
StateDirectory=hnam-cms
StateDirectoryMode=0700
UMask=0077
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
NoNewPrivileges=yes
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

`StateDirectory` gives the service a writable directory for SQLite and its
journal or WAL files while the rest of the filesystem is protected. Leave
the database and its sidecars accessible only to the service identity.
Run maintenance or a scheduled-publication worker with the same filesystem
access model. Avoid changing ownership while the service is writing.

```sh
sudo systemd-analyze verify /etc/systemd/system/hnam-cms.service
sudo systemctl daemon-reload
sudo systemctl enable --now hnam-cms.service
```

### Nginx

Place these server blocks in the HTTP configuration. Provide real certificate
and key paths for the hostname. The port 80 block redirects HTTP to HTTPS.

```nginx
server {
    listen 80;
    server_name cms.example.org;
    return 308 https://cms.example.org$request_uri;
}

server {
    listen 443 ssl;
    server_name cms.example.org;
    ssl_certificate     /etc/ssl/cms.example.org/fullchain.pem;
    ssl_certificate_key /etc/ssl/cms.example.org/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:8098;
        proxy_set_header Host cms.example.org;
        proxy_set_header X-Forwarded-Proto https;
    }
}
```

Run `sudo nginx -t` before reloading. Keep the editor and API on the same
public origin and leave the proxy cache disabled for those paths.

### Caddy

With DNS pointing to the proxy and ports 80 and 443 available, Caddy can
provision the site certificate. Place the following in the Caddyfile.

```caddyfile
cms.example.org {
    reverse_proxy 127.0.0.1:8098
}
```

Run `caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile` before
reloading. Choose one TLS proxy for the hostname.

After enabling the proxy, request `https://cms.example.org/` and test editor
login from `https://cms.example.org/admin/`. Verify that the CMS listener is
reachable on loopback only and review service logs with
`journalctl -u hnam-cms.service` if startup fails.

See [systemd service sandboxing](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html),
[Nginx proxy directives](https://nginx.org/en/docs/http/ngx_http_proxy_module.html),
and [Caddy reverse proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy).
