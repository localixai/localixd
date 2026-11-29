localixd holds the code of the crates below, each under its own licence. Each licence's text
follows once, with every crate that ships it under that text.
SQLite, compiled into the binary through libsqlite3-sys, is in the public domain.
{{#each licenses}}

== {{{name}}} ({{{id}}})
{{#each used_by}}
- {{{crate.name}}} {{{crate.version}}}
{{/each}}

{{{text}}}
{{/each}}
