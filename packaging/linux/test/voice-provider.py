#!/usr/bin/env python3
"""A scripted speech-to-speech provider: OpenAI's Realtime protocol over a
WebSocket on 127.0.0.1:8091, which the hub may reach unencrypted because it
is on the hub's machine. It does not listen to what it hears, only to how
much: after a second of the caller's audio it is asked about the calendar
and answers aloud; two seconds after that it hands checking the nightly
build to the bot's engine, and says what came back. Its voice is a tone."""
import base64
import hashlib
import json
import math
import socket
import struct
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

RATE = 24000
GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


def tone(seconds, pitch):
    """Raw audio at the call's rate, mono, 16-bit little-endian."""
    count = int(RATE * seconds)
    return b"".join(
        struct.pack("<h", int(8000 * math.sin(2 * math.pi * pitch * i / RATE))) for i in range(count)
    )


class Socket:
    """The server's end of a WebSocket: text frames out, and the client's
    masked frames in."""

    def __init__(self, stream):
        self.stream = stream
        self.lock = threading.Lock()

    def send(self, event):
        data = json.dumps(event).encode()
        if len(data) < 126:
            head = struct.pack("!BB", 0x81, len(data))
        elif len(data) < 1 << 16:
            head = struct.pack("!BBH", 0x81, 126, len(data))
        else:
            head = struct.pack("!BBQ", 0x81, 127, len(data))
        with self.lock:
            self.stream.sendall(head + data)

    def exactly(self, count):
        data = b""
        while len(data) < count:
            piece = self.stream.recv(count - len(data))
            if not piece:
                raise ConnectionError("closed")
            data += piece
        return data

    def receive(self):
        """The next text message, or None once the client closes."""
        message = b""
        while True:
            first, second = self.exactly(2)
            opcode, size = first & 0x0F, second & 0x7F
            if size == 126:
                size = struct.unpack("!H", self.exactly(2))[0]
            elif size == 127:
                size = struct.unpack("!Q", self.exactly(8))[0]
            mask = self.exactly(4) if second & 0x80 else b"\0\0\0\0"
            payload = bytes(b ^ mask[i % 4] for i, b in enumerate(self.exactly(size)))
            if opcode == 0x8:
                return None
            if opcode == 0x9:
                with self.lock:
                    self.stream.sendall(struct.pack("!BB", 0x8A, len(payload)) + payload)
                continue
            message += payload
            if first & 0x80 and opcode in (0x0, 0x1, 0x2):
                return message.decode()


class Call:
    def __init__(self, ws):
        self.ws = ws
        self.heard = 0
        self.step = 0
        self.speaking = False

    def say(self, text, seconds, pitch):
        """Speaks in real time, so the caller hears it as it comes."""
        self.speaking = True
        words = text.split(" ")
        chunk = 0.1
        audio = tone(seconds, pitch)
        pieces = [audio[i : i + int(RATE * chunk) * 2] for i in range(0, len(audio), int(RATE * chunk) * 2)]
        for i, piece in enumerate(pieces):
            if i < len(words):
                self.ws.send({"type": "response.output_audio_transcript.delta", "delta": words[i] + " "})
            self.ws.send({"type": "response.output_audio.delta", "delta": base64.b64encode(piece).decode()})
            time.sleep(chunk)
        rest = " ".join(words[len(pieces) :])
        if rest:
            self.ws.send({"type": "response.output_audio_transcript.delta", "delta": rest})
        self.ws.send({"type": "response.output_audio_transcript.done", "transcript": text})
        self.heard = 0
        self.speaking = False

    def asked(self, transcript):
        self.ws.send({"type": "input_audio_buffer.speech_started"})
        self.ws.send({"type": "conversation.item.input_audio_transcription.completed", "transcript": transcript})

    def hear(self, event):
        kind = event["type"]
        if kind == "input_audio_buffer.append":
            if self.speaking:
                return
            self.heard += len(base64.b64decode(event["audio"]))
            if self.step == 0 and self.heard >= RATE * 2:
                self.step = 1
                self.asked("What is on my calendar today?")
                threading.Thread(
                    target=self.say, args=("You have the standup at ten and a review at three.", 3.0, 440), daemon=True
                ).start()
            elif self.step == 1 and self.heard >= RATE * 2 * 2:
                self.step = 2
                self.asked("Did the nightly build pass?")
                arguments = json.dumps({"task": "Check that the nightly build passed"})
                self.ws.send(
                    {"type": "response.function_call_arguments.done", "call_id": "c1", "name": "work", "arguments": arguments}
                )
        elif kind == "response.create" and self.step == 2:
            self.step = 3
            threading.Thread(target=self.say, args=("It passed. All 28 hub tests are green.", 2.5, 520), daemon=True).start()


class Provider(BaseHTTPRequestHandler):
    # A WebSocket's handshake is HTTP/1.1.
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        if self.headers.get("Authorization") != "Bearer scripted-key":
            self.send_response(401)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        accept = base64.b64encode(hashlib.sha1((self.headers["Sec-WebSocket-Key"] + GUID).encode()).digest()).decode()
        self.send_response(101)
        self.send_header("Upgrade", "websocket")
        self.send_header("Connection", "Upgrade")
        self.send_header("Sec-WebSocket-Accept", accept)
        self.end_headers()
        self.wfile.flush()
        ws = Socket(self.connection)
        call = Call(ws)
        try:
            while (text := ws.receive()) is not None:
                call.hear(json.loads(text))
        except (ConnectionError, OSError):
            pass
        self.close_connection = True


ThreadingHTTPServer.allow_reuse_address = True
socket.setdefaulttimeout(None)
ThreadingHTTPServer(("127.0.0.1", 8091), Provider).serve_forever()
