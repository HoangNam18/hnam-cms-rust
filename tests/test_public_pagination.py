import http.client
import os
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

from acceptance import publish, save_draft, server


class PaginationTests(unittest.TestCase):
    def test_page_boundaries_and_public_order(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "cms.db"
            source = root / "article.txt"
            source.write_text("An excerpt", encoding="utf-8")
            for index in reversed(range(21)):
                slug = f"post-{index:02}"
                save_draft(binary, db, slug, slug, source)
                publish(binary, db, slug)
            save_draft(binary, db, "hidden", "Hidden draft", source)
            with closing(sqlite3.connect(db)) as sql, sql:
                sql.execute("UPDATE articles SET published_at=1700000000 WHERE published_revision_id IS NOT NULL")
            with server(binary, db, root / "server.log") as port:
                def fetch(path, method="GET"):
                    with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=10)) as conn:
                        conn.request(method, path)
                        response = conn.getresponse()
                        return response.status, response.read().decode()

                status, first = fetch("/")
                self.assertEqual(status, 200)
                offsets = [first.index(f'href="/articles/post-{index:02}"') for index in range(20)]
                self.assertEqual(offsets, sorted(offsets))
                self.assertNotIn("/articles/post-20", first)
                self.assertNotIn("/articles/hidden", first)
                self.assertIn("An excerpt", first)
                self.assertIn('rel="next" href="/?page=2"', first)
                self.assertNotIn('rel="prev"', first)
                status, second = fetch("/?page=2")
                self.assertEqual(status, 200)
                self.assertIn("/articles/post-20", second)
                self.assertNotIn("/articles/post-19", second)
                self.assertIn('rel="prev" href="/?page=1"', second)
                self.assertNotIn('rel="next"', second)
                self.assertEqual(fetch("/?page=2", "HEAD"), (200, ""))
                self.assertEqual(fetch("/?page=3")[0], 404)
                for value in ("0", "-1", "abc", "9999999999999999999", "10001"):
                    self.assertEqual(fetch("/?page=" + value)[0], 400)
