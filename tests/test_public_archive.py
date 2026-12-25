import http.client
import os
import sqlite3
import tempfile
import unittest
from contextlib import closing
from datetime import datetime, timezone
from pathlib import Path

from acceptance import publish, request, save_draft, server


class PublicArchiveTests(unittest.TestCase):
    def test_archive_has_utc_boundaries_and_excludes_drafts(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "cms.db"
            body = root / "article.txt"
            body.write_text("Archive fixture", encoding="utf-8")
            dates = {
                "before": "2023-12-31T23:59:59",
                "alpha": "2024-02-01T00:00:00",
                "beta": "2024-02-01T00:00:00",
                "later": "2024-02-29T23:59:59",
                "march": "2024-03-01T00:00:00",
                "after": "2025-01-01T00:00:00",
            }
            for slug in dates:
                save_draft(binary, db, slug, slug, body)
                publish(binary, db, slug)
            save_draft(binary, db, "hidden", "Hidden draft", body)
            with closing(sqlite3.connect(db)) as database, database:
                for slug, date in dates.items():
                    timestamp = int(datetime.fromisoformat(date).replace(tzinfo=timezone.utc).timestamp())
                    database.execute("UPDATE articles SET published_at = ? WHERE slug = ?", (timestamp, slug))
            with server(binary, db, root / "server.log") as port:
                month = request(port, "/archive/2024/02", 200, "no-cache")
                self.assertIn("Lưu trữ · 2024-02", month)
                ids = [month.index(f'href="/articles/{slug}"') for slug in ("later", "alpha", "beta")]
                self.assertEqual(ids, sorted(ids))
                for excluded in ("before", "march", "after", "hidden"):
                    self.assertNotIn(f'href="/articles/{excluded}"', month)
                year = request(port, "/archive/2024", 200, "no-cache")
                self.assertIn('href="/articles/march"', year)
                for excluded in ("before", "after", "hidden"):
                    self.assertNotIn(f'href="/articles/{excluded}"', year)
                self.assertNotIn('href="/articles/', request(port, "/archive/2024/01", 200, "no-cache"))
                self.assertEqual(request(port, "/archive/2024", 200, "no-cache", method="HEAD"), "")
                for invalid in ("/archive/nope", "/archive/0000", "/archive/2024/2", "/archive/2024/13"):
                    with closing(http.client.HTTPConnection("127.0.0.1", port)) as connection:
                        connection.request("GET", invalid)
                        self.assertEqual(connection.getresponse().status, 404)
