### Changed

- Web research guidance now keeps fetch and extraction in one shell call, reports the final URL, asks documentation servers for markdown through the Accept header, and passes retained pages by an exact scratch path instead of shell state. Successful lookups such as an issue inventory are reused instead of re-fetched, and article URLs come from a site's own index, sitemap or llms.txt rather than memory.
