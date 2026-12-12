"""Trice as a Windows Agent Arena agent.

Trice runs inside the Windows VM, in the logged-in desktop session, because
it operates apps through UI Automation. So this agent does not decide
actions itself. Its first predict() puts trice.exe's request in the VM,
starts `trice do` there in the background, polls until it ends (the VM
server answers each request within seconds, never holding one open for the
length of a task), and then returns DONE, or FAIL when Trice says the task
cannot be done.

What FAIL means here:
  * Trice ended with "not done" (nonzero exit: its own check found the task
    unfinished, or the model gave up, or the time ran out), or
  * Trice's final answer begins with INFEASIBLE, a word the request asks for
    when the app, file or setting the task names does not exist.
Everything else is DONE and WAA's own evaluator decides from the final
state of the PC. Nothing here looks at the evaluator or the expected state.

The API key goes to the VM as a file that is deleted after each task. It is
never part of a command, a URL or a log line.
"""
import json
import logging
import os
import re
import time
from typing import Dict, List, Optional, Tuple

import requests

logger = logging.getLogger("desktopenv.agent.trice")

RUN_DIR = r"C:\trice-run"
TRICE_DIR = r"C:\trice"

# The only addition to the instruction. WAA's own agents are told to answer
# FAIL for tasks that cannot be done; this is how Trice is told, in words it
# already understands (its prompt says to "say plainly what cannot be done").
INFEASIBLE_NOTE = (
    "\n\n(If this cannot be done on this PC, because the app, file or setting "
    "it names does not exist, change nothing and begin your final answer with "
    "the word INFEASIBLE.)"
)


class TriceAgent:
    def __init__(
        self,
        emulator_ip: str = "20.20.20.21",
        model: str = "claude-opus-5-5",
        cap_seconds: int = 600,
        trice_zip: Optional[str] = None,
        run_trice: bool = True,
    ):
        self.http = f"http://{emulator_ip}:5000"
        self.model = model
        self.cap_seconds = cap_seconds
        self.trice_zip = trice_zip
        self.run_trice = run_trice
        # WAA reads this to pick how actions are sent; Trice sends none.
        self.action_space = "code_block"
        self.installed = False
        self.last: Dict = {}
        here = os.path.dirname(os.path.abspath(__file__))
        self.ps1 = os.path.join(here, "run-trice.ps1")

    # -- talking to the server in the VM ---------------------------------

    def _post(self, path: str, **kwargs):
        return requests.post(self.http + path, timeout=kwargs.pop("timeout", 60), **kwargs)

    def _powershell(self, script: str, timeout: int = 100, check: bool = False) -> str:
        """Runs a PowerShell snippet in the VM and returns its output."""
        r = self._post(
            "/execute",
            json={"command": ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], "shell": False},
            timeout=timeout,
        )
        r.raise_for_status()
        data = r.json()
        if data.get("status") != "success":
            raise RuntimeError(f"VM command failed: {data.get('message')}")
        text = (data.get("output") or "") + (data.get("error") or "")
        if check and data.get("returncode") != 0:
            raise RuntimeError(f"VM command exited with {data.get('returncode')}: {text.strip()[:300]}")
        return text

    def _upload(self, local: str, remote: str, data: Optional[bytes] = None) -> None:
        body = data if data is not None else open(local, "rb").read()
        r = self._post(
            "/setup/upload",
            data={"file_path": remote},
            files={"file_data": (os.path.basename(remote), body)},
            timeout=600,
        )
        r.raise_for_status()

    def _download(self, remote: str) -> Optional[bytes]:
        try:
            r = self._post("/file", data={"file_path": remote}, timeout=120)
        except requests.RequestException:
            return None
        return r.content if r.status_code == 200 else None

    # -- installing Trice -------------------------------------------------

    def install(self) -> None:
        """Puts the trice build and the runner script in the VM, once."""
        if self.installed or not self.run_trice:
            return
        if not self.trice_zip or not os.path.exists(self.trice_zip):
            raise RuntimeError("no trice zip to install")
        self._powershell(f"New-Item -ItemType Directory -Force '{RUN_DIR}','{TRICE_DIR}' | Out-Null")
        self._upload(self.trice_zip, RUN_DIR + r"\trice.zip")
        self._powershell(
            f"Expand-Archive -Force '{RUN_DIR}\\trice.zip' '{TRICE_DIR}'; Remove-Item '{RUN_DIR}\\trice.zip'; "
            f"(Get-Item '{TRICE_DIR}\\trice.exe').Length"
        )
        self._upload(self.ps1, RUN_DIR + r"\run-trice.ps1")
        version = self._powershell(f"& '{TRICE_DIR}\\trice.exe' help; exit $LASTEXITCODE", check=True)
        logger.info("Trice installed in the VM: %s", version.strip()[:120])
        self.installed = True

    def reset(self, *_args, **_kwargs) -> None:
        self.last = {}

    # -- one task ----------------------------------------------------------

    def predict(self, instruction: str, obs: Dict) -> Tuple[str, List[str], Dict, None]:
        """Runs Trice on the task; returns (response, [final action], logs, None)."""
        started = time.time()
        info: Dict = {"instruction": instruction, "model": self.model, "cap_seconds": self.cap_seconds}
        if not self.run_trice:
            info.update(final="DONE", reason="dry run: Trice was not started")
            self.last = info
            return "dry run", ["DONE"], info, None
        self.install()
        key = os.environ.get("ANTHROPIC_API_KEY", "")
        if not key:
            raise RuntimeError("ANTHROPIC_API_KEY is not set for the agent")
        # Fresh run folder; the key file exists only while Trice runs.
        self._powershell(
            f"Remove-Item -Force -ErrorAction SilentlyContinue '{RUN_DIR}\\result.json','{RUN_DIR}\\out.txt','{RUN_DIR}\\err.txt','{RUN_DIR}\\log.jsonl'"
        )
        self._upload("", RUN_DIR + r"\task.txt", (instruction + INFEASIBLE_NOTE).encode("utf-8"))
        self._upload("", RUN_DIR + r"\model.txt", self.model.encode("utf-8"))
        self._upload("", RUN_DIR + r"\key.txt", key.encode("utf-8"))
        del key
        code = (
            "import subprocess\n"
            "subprocess.Popen(['powershell.exe','-NoProfile','-ExecutionPolicy','Bypass','-File',"
            f"r'{RUN_DIR}\\run-trice.ps1','-CapSeconds','{self.cap_seconds}'],"
            "creationflags=0x08000000,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,"
            "stderr=subprocess.DEVNULL,close_fds=True)\n"
        )
        r = self._post("/execute_windows", json={"command": code})
        r.raise_for_status()
        # Poll. The runner script stops Trice after cap_seconds and writes
        # result.json either way; the extra minute covers a hung runner.
        deadline = time.time() + self.cap_seconds + 90
        result = None
        while time.time() < deadline:
            time.sleep(8)
            raw = self._download(RUN_DIR + r"\result.json")
            if raw:
                result = json.loads(raw.decode("utf-8-sig"))
                break
        # Whatever happened, the key does not stay on the VM.
        try:
            self._powershell(f"Remove-Item -Force -ErrorAction SilentlyContinue '{RUN_DIR}\\key.txt'")
        except Exception as e:  # noqa: BLE001
            logger.error("could not remove the key file: %s", e)
        out = (self._download(RUN_DIR + r"\out.txt") or b"").decode("utf-8", "replace")
        err = (self._download(RUN_DIR + r"\err.txt") or b"").decode("utf-8", "replace")
        log = self._download(RUN_DIR + r"\log.jsonl")
        info.update(
            out=out,
            err=err,
            trice_log=log.decode("utf-8", "replace") if log else "",
            wall_seconds=round(time.time() - started, 1),
        )
        final, reason = self._decide(result, out, err)
        info.update(result=result, final=final, reason=reason, tokens=parse_tokens(out))
        self.last = info
        logger.info("Trice finished: %s (%s)", final, reason)
        return reason, [final], info, None

    @staticmethod
    def _decide(result: Optional[dict], out: str, err: str) -> Tuple[str, str]:
        if result is None:
            return "FAIL", "the runner in the VM never reported (hung or crashed)"
        if result.get("timed_out"):
            return "FAIL", "Trice ran out of time"
        said = out.strip().splitlines()
        # What Trice said last, ignoring its token line and step marks.
        words = [l.strip() for l in said if l.strip() and not l.startswith(("Tokens:", "  ✓", "  ✗", "  …"))]
        last = words[-1] if words else ""
        if re.match(r"^\W*INFEASIBLE\b", last, re.I) or any(re.match(r"^\W*INFEASIBLE\b", l, re.I) for l in words[-3:]):
            return "FAIL", "Trice said the task is infeasible"
        if result.get("exit_code") != 0:
            why = (err.strip().splitlines() or ["no reason given"])[-1]
            return "FAIL", f"Trice did not finish the task: {why[:300]}"
        return "DONE", "Trice finished the task"


def parse_tokens(out: str) -> Dict[str, int]:
    """Reads the line `trice do` prints: Tokens: N read (P% from the cache), M written."""
    m = re.search(r"Tokens: (\d+) read \((\d+)% from the cache\), (\d+) written", out)
    if not m:
        return {}
    read, pct, written = int(m.group(1)), int(m.group(2)), int(m.group(3))
    return {"input": read, "cached": read * pct // 100, "output": written}
