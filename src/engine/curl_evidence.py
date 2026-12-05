"""Implementation of hibiscus_evidence in Hibiscus shell sessions."""

import argparse
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import urlsplit


LIMIT = 2 * 1024 * 1024


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.parts = []
        self.title = []
        self.in_title = False
        self.hidden = 0

    def handle_starttag(self, tag, attrs):
        if tag in ("script", "style"):
            self.hidden += 1
        elif tag == "title":
            self.in_title = True
        elif tag in ("p", "li", "div", "br", "tr", "h1", "h2", "h3"):
            self.parts.append("\n")

    def handle_endtag(self, tag):
        if tag in ("script", "style"):
            self.hidden = max(0, self.hidden - 1)
        elif tag == "title":
            self.in_title = False
        elif tag in ("p", "li", "div", "tr", "h1", "h2", "h3"):
            self.parts.append("\n")

    def handle_data(self, data):
        if not self.hidden:
            (self.title if self.in_title else self.parts).append(data)


def lookup(args):
    url = urlsplit(args.url)
    if url.scheme not in ("https", "http") or not url.hostname or url.username is not None:
        raise ValueError("Supply an HTTP(S) URL without credentials")
    if not args.phrase.strip():
        raise ValueError("Supply a phrase to look for")
    if args.keep and not (args.keep.is_absolute() and args.keep.is_dir()):
        raise ValueError("--keep-dir takes an existing absolute directory; omit the filename. Omit the option entirely for evidence only.")
    cmd = [
        "curl", "-q", "-fsSL", "--globoff", "--disallow-username-in-url",
        "--connect-timeout", "5", "--max-time", "15", "--max-redirs", "3",
        "--proto", "=http,https", "--proto-redir", "=http,https",
        "--max-filesize", str(LIMIT), "-H",
        "Accept: text/markdown, text/plain;q=0.8, text/html;q=0.7",
        "-w", "\n%{http_code}\t%{url_effective}\t%{content_type}", "--", args.url,
    ]
    # Older curl releases only enforce --max-filesize for known lengths.
    with subprocess.Popen(cmd, stdout=subprocess.PIPE) as child:
        result = child.stdout.read(LIMIT + 16385)
        if len(result) > LIMIT + 16384:
            child.kill()
            raise ValueError("Response exceeds the size limit")
        status = child.wait()
    body, sep, trailer = result.rpartition(b"\n")
    if not sep:
        raise ValueError("curl did not return transfer metadata")
    http, final_url, mime = trailer.decode("utf-8", "replace").split("\t", 2)
    evidence = {"url": final_url, "http": http}
    if status or not http.startswith("2"):
        return dict(evidence, outcome="fetch_failed", curl_exit=status), 1
    if len(body) > LIMIT:
        raise ValueError("Response exceeds the size limit")
    text = body.decode("utf-8", "replace")
    title = ""
    if "html" in mime.lower() or re.match(r"\s*<(?:!doctype|html|title|head|body)\b", text, re.I):
        page = Page()
        page.feed(text)
        page.close()
        title = "".join(page.title)
        text = "".join(page.parts)
    else:
        heading = re.search(r"^#\s+(.+)$", text, re.M)
        if heading:
            title = heading[1]
    if title.strip():
        evidence["title"] = " ".join(title.split())[:200]
    if args.keep:
        with tempfile.NamedTemporaryFile(dir=args.keep, suffix=".txt", prefix="evidence-",
                                         mode="w", encoding="utf-8", delete=False) as saved:
            try:
                saved.write(text)
                saved.flush()
            except OSError:
                saved.close()
                Path(saved.name).unlink()
                raise
            evidence["path"] = saved.name
    passage = " ".join(text.split())
    match = re.search(re.escape(" ".join(args.phrase.split())), passage, re.I)
    if not match:
        return dict(evidence, outcome="no_phrase_match", preview=passage[:600]), 2
    start = max(0, match.start() - 180)
    return dict(evidence, outcome="passage", passage=passage[start:start + 600]), 0


def main():
    parser = argparse.ArgumentParser(prog="hibiscus_evidence")
    parser.add_argument("url")
    parser.add_argument("phrase")
    parser.add_argument("--keep-dir", "--keep", dest="keep", type=Path, metavar="ABSOLUTE_SCRATCH_DIR")
    try:
        evidence, status = lookup(parser.parse_args())
    except (OSError, ValueError) as error:
        evidence, status = {"outcome": "failed", "error": str(error)}, 1
    print(json.dumps(evidence, ensure_ascii=True))
    return status


if __name__ == "__main__":
    sys.exit(main())
