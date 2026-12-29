import json
import os
import tempfile
import unittest
import xml.etree.ElementTree as ET
from datetime import datetime
from pathlib import Path

from acceptance import cli, publish, save_draft, server
from http.client import HTTPConnection
from contextlib import closing


class AtomTests(unittest.TestCase):
    def test_feed_tracks_published_revisions_with_canonical_links(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "cms.db"
            source = root / "article.txt"
            source.write_text("Body", encoding="utf-8")
            save_draft(binary, db, "public", 'Public & <news> "đ"', source)
            save_draft(binary, db, "private", "Private", source)
            ns = {"a": "http://www.w3.org/2005/Atom"}
            with server(binary, db, root / "server.log") as port:
                origin = f"http://127.0.0.1:{port}"
                def get(method="GET"):
                    with closing(HTTPConnection("127.0.0.1", port, timeout=10)) as conn:
                        conn.request(method, "/feed.atom", headers={"Host": "unrelated.example"})
                        response = conn.getresponse()
                        self.assertEqual(response.status, 200)
                        self.assertEqual(response.getheader("Content-Type"), "application/atom+xml; charset=utf-8")
                        self.assertEqual(response.getheader("Cache-Control"), "no-cache")
                        return response.read()

                empty = ET.fromstring(get())
                self.assertEqual(empty.findall("a:entry", ns), [])
                self.assertIsNotNone(empty.find("a:author/a:name", ns))
                publish(binary, db, "public")
                feed = ET.fromstring(get())
                self.assertEqual(feed.find("a:link[@rel='self']", ns).get("href"), origin + "/feed.atom")
                [entry] = feed.findall("a:entry", ns)
                self.assertEqual(entry.findtext("a:title", namespaces=ns), 'Public & <news> "đ"')
                self.assertEqual(entry.findtext("a:id", namespaces=ns), origin + "/articles/public")
                datetime.strptime(entry.findtext("a:updated", namespaces=ns), "%Y-%m-%dT%H:%M:%S%z")
                self.assertEqual(get("HEAD"), b"")
                version = json.loads(cli(binary, db, "revisions", "-slug", "public"))["lock_version"]
                cli(binary, db, "edit", "-slug", "public", "-title", "Pending edit", "-file", str(source),
                    "-version", str(version))
                self.assertNotIn(b"Pending edit", get())
                publish(binary, db, "public")
                self.assertIn(b"Pending edit", get())
