# Site locales

Use `locales` to list the site's default and enabled locale tags. Without
configuration, an existing SQLite database reports Vietnamese (`vi`).

```sh
cms --db cms.db locales
cms --db cms.db locales --enabled vi,en-GB,zh-Hant-TW
cms --db cms.db locales --default en-GB --enabled en-GB,zh-Hant-TW
```

The command accepts language tags with an optional script, region, and
variants, such as `vi`, `en-GB`, or `zh-Hant-TW`. Tags are normalized
to their standard case and compared case-insensitively. The default
must be in the enabled list. To remove the default, choose its
replacement in the same command. Updates take effect together and output
is returned as JSON. This setting is available for future translation
features. It does not change public route paths or translate articles.
