"""Isolated test with the real Anki server, scheduler and a second client."""
import os
import socket
import subprocess
import sys
import tempfile
import time
import json
from pathlib import Path

from anki.collection import Collection
from worker import session, sync


def check(root, endpoint):
    phone = Collection(str(root / "phone.anki2"))
    note = phone.new_note(phone.models.current())
    note["Front"], note["Back"] = "Capital of Italy?", "Rome"
    phone.add_note(note, 1)
    auth = phone.sync_login("tester", "localtest", endpoint)
    phone.close_for_full_sync()
    phone.full_upload_or_download(auth=auth, server_usn=None, upload=True)
    phone.reopen(after_full_sync=True)
    bot = Collection(str(root / "bot.anki2"))
    out = []
    def commands():
        yield '"next"'
        assert "Italy" in out[0]["Question"] and "Rome" in out[0]["Answer"]
        yield json.dumps({"id": out[0]["cardId"], "ease": 3})
    session(bot, endpoint, "tester", "localtest", "Default", commands(), out.append)
    assert out[-1]["saved"]
    sync(phone, auth)
    assert phone.db.scalar("select count(*) from revlog where ease=3") == 1
    assert phone.get_card(out[0]["cardId"]).reps == 1
    bot.close()
    phone.close()
    print("PASS • one Good rating synced to second client")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        proc = subprocess.Popen([sys.executable, "-m", "anki.syncserver"],
            env=dict(os.environ, SYNC_BASE=tmp+"/server", SYNC_HOST="127.0.0.1",
                     SYNC_PORT=str(port), SYNC_USER1="tester:localtest"))
        try:
            for _ in range(60):
                with socket.socket() as sock:
                    if not sock.connect_ex(("127.0.0.1", port)):
                        break
                time.sleep(.1)
            check(Path(tmp), f"http://127.0.0.1:{port}/")
        finally:
            proc.terminate()
            proc.wait(timeout=10)
