BEGIN TRANSACTION;
CREATE TABLE articles (
    id INTEGER PRIMARY KEY,
    slug TEXT UNIQUE NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    published_at INTEGER
);
INSERT INTO "articles" VALUES(1,'go-published','Bài từ Go','Bài đã xuất bản từ Go.
Dòng thứ hai.
',1797053140);
INSERT INTO "articles" VALUES(2,'go-draft','Nháp từ Go','Bản nháp chưa xuất bản.
',NULL);
CREATE INDEX articles_published ON articles (published_at DESC, slug)
WHERE published_at IS NOT NULL;
COMMIT;
PRAGMA user_version = 1;
