# What the reader keeps

One SQLite database, `db/comics.db`, in a folder the program names (`witty_comic::store`). A server
names the module's data folder; an app names its own. People and comics are ids of the program's own,
kept as text. In an app with no server there is one person.

| Table | One row for | Columns |
|---|---|---|
| `annotations` | a bookmark, highlight or piece of handwriting | `id`, `user_id`, `item_id`, `kind` (`bookmark`, `highlight`, `ink`), `chapter` (the page, from 0), `pos`, `quote`, `prefix`, `suffix`, `color`, `note`, `data` (handwriting, as the reader writes it), `created` (Unix milliseconds) |
| `places` | how far a person is in a comic | `user_id`, `item_id`, `position` (page plus how far into it), `total`, `done`, `at` (Unix seconds) |
| `reader_settings` | a person's reader settings | `user_id`, `json` (one JSON object) |
| `posters` | a comic whose poster was made | `item_id`, `key` (names the file it was made from) |
| `schema` | the version of the above | `version` |
