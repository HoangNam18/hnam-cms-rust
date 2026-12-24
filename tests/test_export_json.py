import json
import os
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

from acceptance import cli, publish, save_draft


class ExportTests(unittest.TestCase):
    def test_snapshot_is_ordered_read_only_and_excludes_accounts(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            db = root / "snapshot #1.db"
            cli(binary, db, "export-json", succeeds=False)
            self.assertFalse(db.exists())
            source = root / "body.txt"
            source.write_text('Public & <text> “đ”', encoding="utf-8")
            save_draft(binary, db, "z-last", "Zebra", source)
            publish(binary, db, "z-last")
            source.write_text("Private draft", encoding="utf-8")
            save_draft(binary, db, "a-first", "Alpha", source)
            with closing(sqlite3.connect(db)) as sql, sql:
                sql.execute(
                    "INSERT INTO users(username,role,salt,password_hash) VALUES "
                    "('private-operator','administrator',zeroblob(16),zeroblob(32))"
                )
                sql.execute("INSERT INTO sessions VALUES (zeroblob(32),1,2000000000)")
            before = db.read_bytes()
            text = cli(binary, db, "export-json")
            self.assertEqual(text, cli(binary, db, "export-json"))
            self.assertEqual(before, db.read_bytes())
            value = json.loads(text)
            self.assertEqual(set(value), {
                "format_version", "articles", "revisions", "publication_events", "withdrawals",
            })
            self.assertEqual(value["format_version"], 1)
            self.assertEqual([article["slug"] for article in value["articles"]], ["a-first", "z-last"])
            first, last = value["articles"]
            self.assertIsNone(first["published_revision_id"])
            self.assertEqual(last["published_revision_id"], value["publication_events"][0]["revision_id"])
            self.assertEqual({revision["body"] for revision in value["revisions"]},
                             {'Public & <text> “đ”', "Private draft"})
            self.assertEqual(value["withdrawals"], [])
            self.assertNotIn("private-operator", text)

    def test_older_schema_does_not_get_migrated_by_export(self):
        binary = Path(os.environ["CMS_TEST_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as directory:
            db = Path(directory) / "v5.db"
            with closing(sqlite3.connect(db)) as sql, sql:
                sql.execute("PRAGMA user_version = 5")
            cli(binary, db, "export-json", succeeds=False)
            with closing(sqlite3.connect(db)) as sql:
                self.assertEqual(sql.execute("PRAGMA user_version").fetchone(), (5,))
