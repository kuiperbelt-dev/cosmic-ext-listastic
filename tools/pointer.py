"""A virtual pointer and keyboard inside a vdesk instance (vinput.py), driven from the checks in this folder."""
import subprocess, time


class Pointer:
    def __init__(self, vinput, sock, w, h, procs):
        self.p = subprocess.Popen(["python3", "-I", vinput, sock, str(w), str(h)], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, text=True, stderr=subprocess.DEVNULL)
        procs.append(self.p)
        time.sleep(1.0)

    def send(self, line):
        self.p.stdin.write(line + "\n")
        self.p.stdin.flush()
        assert self.p.stdout.readline().strip() == "done"

    def move(self, x, y):
        self.send(f"move {x} {y}")

    def click(self, x, y):
        self.move(x, y); time.sleep(0.1); self.send("down"); time.sleep(0.06); self.send("up"); time.sleep(0.25)

    def double_click(self, x, y):
        self.move(x, y); time.sleep(0.1)
        for _ in range(2):
            self.send("down"); time.sleep(0.04); self.send("up"); time.sleep(0.08)
        time.sleep(0.3)

    def drag(self, x0, y0, x1, y1, steps=8):
        self.move(x0, y0); time.sleep(0.15); self.send("down"); time.sleep(0.15)
        for i in range(1, steps + 1):
            self.move(x0 + (x1 - x0) * i // steps, y0 + (y1 - y0) * i // steps); time.sleep(0.08)
        time.sleep(0.15); self.send("up"); time.sleep(0.4)

    def key(self, k):
        self.send(f"key {k}"); time.sleep(0.25)

    def chord(self, c):
        self.send(f"chord {c}"); time.sleep(0.3)

    def text(self, t):
        for i, word in enumerate(t.split(" ")):
            if i:
                self.send("key space")
            if word:
                self.send(f"text {word}")
        time.sleep(0.3)
