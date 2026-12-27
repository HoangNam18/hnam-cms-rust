# Public site templates

Start with the embedded public layout and save your customized copy as
`page.html` in a directory controlled by the CMS operator. Pass that
directory at startup.

```sh
cms --db cms.db serve --templates-dir ./templates
```

The override applies to the home page and published article pages.
The admin interface, private preview, and static export continue to
use their embedded templates. If the directory contains no `page.html`,
the server uses its embedded public layout. Missing directories,
malformed templates, linked files, and templates larger than 256 KiB
fail startup. Restart the server after changing the template.

The Go edition uses `html/template`. The Rust edition uses MiniJinja.
Use the embedded `page.html` in your edition as a starting point.
