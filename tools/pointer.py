"""A virtual pointer and keyboard inside a vdesk instance (vinput.py), driven from the checks in this folder."""
import os, subprocess, tempfile, time


class Pointer:
    def __init__(self, vinput, sock, w, h, procs):
        self.p = subprocess.Popen(["python3", "-I", vinput, sock, str(w), str(h)], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, text=True, stderr=subprocess.DEVNULL)
        procs.append(self.p)
        time.sleep(1.0)

    def screen(self):
        with tempfile.TemporaryDirectory() as d:
            shot = os.path.join(d, "s.png")
            subprocess.run(["vdesk", "shot", shot], capture_output=True, check=True)
            with open(shot, "rb") as f:
                return f.read()

    def settle(self, before=None, still=0.4):
        """Waits until the window has drawn what the last input caused: the screen differs from `before` (an
        input that changes nothing waits 5 s) and has then not changed for `still` seconds. A blinking text
        cursor only delays it."""
        start = time.time()
        last, since = self.screen(), time.time()
        while time.time() < start + 20:
            time.sleep(0.2)
            now = self.screen()
            if now != last:
                last, since = now, time.time()
            elif time.time() - since >= still and (now != before or time.time() - start > 5):
                return

    def send(self, line):
        self.p.stdin.write(line + "\n")
        self.p.stdin.flush()
        assert self.p.stdout.readline().strip() == "done"

    def move(self, x, y):
        self.send(f"move {x} {y}")

    def click(self, x, y):
        self.move(x, y); time.sleep(0.3); before = self.screen()
        self.send("down"); time.sleep(0.06); self.send("up"); self.settle(before)

    def drag(self, x0, y0, x1, y1, steps=8):
        self.move(x0, y0); time.sleep(0.15); before = self.screen(); self.send("down"); time.sleep(0.15)
        for i in range(1, steps + 1):
            self.move(x0 + (x1 - x0) * i // steps, y0 + (y1 - y0) * i // steps); time.sleep(0.08)
        time.sleep(0.15); self.send("up"); self.settle(before)

    def key(self, k):
        before = self.screen(); self.send(f"key {k}"); self.settle(before)

    def chord(self, c):
        before = self.screen(); self.send(f"chord {c}"); self.settle(before)

    def text(self, t):
        before = self.screen()
        for i, word in enumerate(t.split(" ")):
            if i:
                self.send("key space")
            if word:
                self.send(f"text {word}")
        self.settle(before)
