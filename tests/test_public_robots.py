from public_metadata_fixture import ORIGIN, PublicMetadataCase


class RobotsTests(PublicMetadataCase):
    def test_crawler_directives_ignore_the_request_host(self):
        for origin in (ORIGIN, None):
            with self.site(origin=origin):
                status, headers, body = self.fetch("/robots.txt")
                self.assertEqual(status, 200)
                self.assertEqual(headers["content-type"], "text/plain; charset=utf-8")
                self.assertEqual(headers["cache-control"], "no-cache")
                self.assertEqual(headers["x-content-type-options"], "nosniff")
                self.assertEqual(body.decode().splitlines(), [
                    "User-agent: *", "Disallow: /admin$", "Disallow: /admin/", "Disallow: /api/",
                    f"Sitemap: {self.origin}/sitemap.xml",
                ])
                self.assertEqual(self.fetch("/robots.txt", method="HEAD")[2], b"")
