"""One private Anki client per session. Only talks to our own sync server."""
import json
import os
from pathlib import Path
import sys
import contextlib

from anki.collection import Collection
from anki.sync_pb2 import SyncCollectionResponse as Result


def sync(col, auth, *, bootstrap=False):
    result = col.sync_collection(auth, False)
    if result.required == Result.FULL_DOWNLOAD and bootstrap and not col.card_count():
        col.close_for_full_sync()
        col.full_upload_or_download(auth=auth, server_usn=None, upload=False)
        col.reopen(after_full_sync=True)
    elif result.required != Result.NO_CHANGES:
        raise RuntimeError("Sync conflict or empty server. No forced upload allowed.")


def session(col, endpoint, user, password, deck_name, incoming, send):
    auth = col.sync_login(user, password, endpoint)
    sync(col, auth, bootstrap=True)
    deck = col.decks.by_name(deck_name)
    if not deck:
        raise ValueError("Configured deck unavailable")
    col.decks.select(deck["id"])
    current = None
    for line in incoming:
        cmd = json.loads(line)
        if cmd == "next":
            if current is None:
                current = col.sched.getCard()
            if current is None:
                send({"cardId": 0})
                return
            send({"cardId": current.id, "Question": current.question(),
                  "Answer": current.answer()})
        elif (current and cmd["id"] == current.id
              and cmd["ease"] in (1, 2, 3, 4)):
            col.sched.answerCard(current, cmd["ease"])
            current = None
            sync(col, auth)
            send({"saved": True})
        else:
            raise ValueError("Unexpected card or rating")


def main():
    wire = sys.stdout
    def send(msg):
        print(json.dumps(msg), file=wire, flush=True)
    with contextlib.redirect_stdout(sys.stderr):
        user, password = os.environ["SYNC_USER1"].split(":", 1)
        col = Collection(str(Path("/data/collection.anki2")))
        try:
            session(col, "http://sync:8080/", user, password,
                    os.environ["DECK"], sys.stdin, send)
        finally:
            col.close()


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print("Review stopped:", type(exc).__name__, file=sys.stderr)
        sys.exit(1)
