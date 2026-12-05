"""Implementation of hibiscus_evidence in Hibiscus shell sessions."""

import argparse
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import sqlite3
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


def closest_preview(text, phrase):
    """Prefer a line containing the query words when exact phrasing differs."""
    terms = {word.rstrip("s") for word in re.findall(r"[^\W_]+", phrase.casefold())
             if len(word) > 1}
    best_score = 0
    preview = " ".join(text.split())[:600]
    for line in text.splitlines():
        # Bound each candidate even when HTML or JSON supplies a very long line.
        for start in range(0, len(line), 500):
            window = line[start:start + 600]
            words = {word.rstrip("s") for word in re.findall(r"[^\W_]+", window.casefold())}
            score = len(terms & words)
            if score > best_score:
                best_score, preview = score, window.strip()
            if terms and score == len(terms):
                return preview
    return preview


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
    return extract_passage(text, args.phrase, evidence)


def extract_passage(text, phrase, evidence):
    passage = " ".join(text.split())
    match = re.search(re.escape(" ".join(phrase.split())), passage, re.I)
    if not match:
        return dict(evidence, outcome="no_phrase_match", preview=closest_preview(text, phrase)), 2
    start = max(0, match.start() - 180)
    return dict(evidence, outcome="passage", passage=passage[start:start + 600],
                next_step="If this answers the claim, use this URL and passage in the report now. Verify the report locally; another source lookup is unnecessary."), 0


def claim_lookup(args):
    """Reserve each transfer before running curl, including across concurrent shells."""
    from contextlib import closing
    directory, label = args.claim
    root = Path(directory)
    if not root.is_absolute() or not root.is_dir() or not label.strip():
        raise ValueError("--claim needs an existing absolute task directory and a claim label")
    if args.keep is None:
        args.keep = root
    db = root / ".hibiscus-claims.sqlite3"
    if db.is_symlink():
        raise ValueError("Claim storage must be inside the task directory")
    with closing(sqlite3.connect(db, isolation_level=None)) as conn:
        conn.execute("CREATE TABLE IF NOT EXISTS attempts (claim TEXT, url TEXT, result TEXT, status INTEGER, PRIMARY KEY(claim,url))")
        conn.execute("BEGIN IMMEDIATE")
        prior = list(conn.execute("SELECT url,result,status FROM attempts WHERE claim=? ORDER BY rowid DESC", (label,)))
        for url, result, status in prior:
            if result is None:
                return {"outcome": "unsettled", "url": url,
                        "next_step": "A previous lookup for this claim has no recorded result. No new fetch was started."}, 1
            record = json.loads(result)
            if args.url in (url, record.get("url")) and record.get("outcome") == "no_phrase_match" and "path" in record:
                path = Path(record["path"])
                if path.is_file() and not path.is_symlink() and path.stat().st_size <= LIMIT * 2:
                    source = {k: record[k] for k in ("url", "http", "title", "path") if k in record}
                    record, status = extract_passage(path.read_text(encoding="utf-8"), args.phrase, source)
                    conn.execute("UPDATE attempts SET result=?,status=? WHERE claim=? AND url=?",
                                 (json.dumps(record), status, label, url))
                    conn.commit()
                    return dict(record, reused=True), status
            if args.url in (url, record.get("url")) or (status == 0 and not args.alternative):
                return dict(record, reused=True), status
        if len(prior) >= 2:
            return {"outcome": "fallback_exhausted",
                    "sources": [json.loads(row[1]) for row in prior],
                    "next_step": "This question has used both sources. Cite the recorded evidence if sufficient, otherwise mark it unverified and continue the task. Keep its original label."}, 2
        conn.execute("INSERT INTO attempts(claim,url) VALUES(?,?)", (label, args.url))
        conn.commit()
        try:
            record, status = lookup(args)
        except (OSError, ValueError) as error:
            record, status = {"outcome": "failed", "error": str(error)}, 1
        conn.execute("UPDATE attempts SET result=?,status=? WHERE claim=? AND url=?",
                     (json.dumps(record), status, label, args.url))
        return record, status


def main():
    parser = argparse.ArgumentParser(prog="hibiscus_evidence")
    parser.add_argument("url")
    parser.add_argument("phrase")
    parser.add_argument("--keep-dir", "--keep", dest="keep", type=Path, metavar="ABSOLUTE_SCRATCH_DIR")
    parser.add_argument("--claim", nargs=2, metavar=("TASK_DIR", "LABEL"))
    parser.add_argument("--alternative", action="store_true",
                        help="Use the one alternative when a previous passage does not answer the claim")
    args = parser.parse_args()
    if args.alternative and not args.claim:
        parser.error("--alternative requires --claim")
    try:
        evidence, status = claim_lookup(args) if args.claim else lookup(args)
    except (OSError, ValueError, sqlite3.Error) as error:
        evidence, status = {"outcome": "failed", "error": str(error)}, 1
    print(json.dumps(evidence, ensure_ascii=True))
    return status


if __name__ == "__main__":
    sys.exit(main())
