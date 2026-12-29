import http.client
import json
import os
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from urllib.parse import urlencode

from acceptance import cli, publish, save_draft, server


def request(port, term, method="GET"):
    with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=10)) as conn:
        conn.request(method, "/search?" + urlencode({"q": term}))
        reply = conn.getresponse()
        return reply.status, {key.lower(): value for key, value in reply.getheaders()}, reply.read().decode()


class SearchTests(unittest.TestCase):
    def test_search_uses_only_published_titles_and_bodies(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "cms.db"
            body = root / "body.txt"
            body.write_text("Harbor Unicode tiếng Việt", encoding="utf-8")
            save_draft(binary, db, "alpha", "First", body)
            publish(binary, db, "alpha")
            body.write_text("Second story 100%_\\literal", encoding="utf-8")
            save_draft(binary, db, "beta", "Harbor & <market>", body)
            publish(binary, db, "beta")
            with closing(sqlite3.connect(db)) as sql, sql:
                sql.execute("UPDATE articles SET published_at = 1700000000 WHERE published_revision_id IS NOT NULL")
            body.write_text("draft-marker", encoding="utf-8")
            version = json.loads(cli(binary, db, "revisions", "-slug", "alpha"))["lock_version"]
            cli(binary, db, "edit", "-slug", "alpha", "-title", "Draft title", "-file", str(body),
                "-version", str(version))
            save_draft(binary, db, "hidden", "Harbor hidden", body)
            with server(binary, db, root / "server.log") as port:
                status, headers, html = request(port, "  HARBOR  ")
                self.assertEqual(status, 200)
                self.assertEqual(headers["cache-control"], "no-store")
                self.assertLess(html.index("/articles/alpha"), html.index("/articles/beta"))
                self.assertIn("Harbor &amp; &lt;market&gt;", html)
                self.assertNotIn("/articles/hidden", html)
                for no_match in ("draft-marker", "Draft title", "%__", "100ab\\", "100%x\\", "\\_", "", "   "):
                    status, _, html = request(port, no_match)
                    self.assertEqual(status, 200)
                    self.assertNotIn("/articles/", html)
                self.assertIn("/articles/beta", request(port, "100%_\\literal")[2])
                self.assertNotIn("/articles/alpha", request(port, "100%_\\literal")[2])
                self.assertIn("/articles/alpha", request(port, "tiếng Việt")[2])
                self.assertIn("&lt;market&gt;", request(port, "<market>")[2])
                self.assertEqual(request(port, "harbor\0tail")[0], 400)
                self.assertEqual(request(port, "x" * 121)[0], 400)
                self.assertEqual(request(port, "harbor", "HEAD")[2], "")
