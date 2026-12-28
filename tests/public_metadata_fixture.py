import http.client
import json
import os
import secrets
import subprocess
import tempfile
import unittest
from contextlib import closing, contextmanager
from html.parser import HTMLParser
from pathlib import Path

from acceptance import cli, publish, save_draft, server


ORIGIN = "https://cms.example.org"
TITLE = 'A "quote" & <news> </script>'
BODY = 'Body "quotes" & <notes>.'


class Metadata(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.canonical = []
        self.meta = {}
        self.structured = []
        self.in_structured = False
        self.feed(html)
        self.close()

    def handle_starttag(self, tag, items):
        attrs = dict(items)
        if tag == "link" and attrs.get("rel") == "canonical":
            self.canonical.append(attrs.get("href"))
        elif tag == "meta":
            key = attrs.get("property") or attrs.get("name")
            if key:
                self.meta[key] = attrs.get("content")
        elif tag == "script" and attrs.get("type") == "application/ld+json":
            self.in_structured = True

    def handle_endtag(self, tag):
        if tag == "script":
            self.in_structured = False

    def handle_data(self, data):
        if self.in_structured:
            self.structured.append(json.loads(data))


class PublicMetadataCase(unittest.TestCase):
    @contextmanager
    def site(self, origin=ORIGIN):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        self.binary = binary
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "cms.db"
            article = root / "body.txt"
            article.write_text(BODY, encoding="utf-8")
            save_draft(binary, db, "published", TITLE, article)
            publish(binary, db, "published")
            save_draft(binary, db, "private", "Private draft", article)
            self.password = secrets.token_hex(16)
            subprocess.run(
                [binary, "-db", str(db), "user", "create", "-username", "editor", "-role", "editor"],
                input=self.password + "\n", text=True, check=True, capture_output=True, timeout=15,
            )
            history = json.loads(cli(binary, db, "revisions", "-slug", "private"))
            revision = history["revisions"][0]["id"]
            args = ("-origin", origin) if origin else ()
            with server(binary, db, root / "cms.log", *args) as port:
                self.port = port
                self.url = f"http://127.0.0.1:{port}"
                self.origin = origin or self.url
                self.preview_path = f"/api/v1/articles/private/preview/{revision}"
                yield

    def fetch(self, path, method="GET", cookie=None, data=None):
        headers = {"Host": "untrusted.example", "Origin": self.origin}
        if cookie:
            headers["Cookie"] = cookie
        payload = None
        if data is not None:
            headers["Content-Type"] = "application/json"
            payload = json.dumps(data).encode("utf-8")
        with closing(http.client.HTTPConnection("127.0.0.1", self.port, timeout=15)) as connection:
            connection.request(method, path, body=payload, headers=headers)
            response = connection.getresponse()
            return response.status, {key.lower(): value for key, value in response.getheaders()}, response.read()


    def article(self):
        status, _, html = self.fetch("/articles/published")
        self.assertEqual(status, 200)
        return Metadata(html.decode("utf-8"))

    def preview(self):
        status, headers, _ = self.fetch(
            "/api/v1/auth/login", method="POST",
            data={"username": "editor", "password": self.password},
        )
        self.assertEqual(status, 200)
        cookie = headers["set-cookie"].split(";", 1)[0]
        status, headers, html = self.fetch(self.preview_path, cookie=cookie)
        self.assertEqual(status, 200)
        self.assertEqual(headers["x-robots-tag"], "noindex")
        return Metadata(html.decode("utf-8"))
