"""A made-up game server for the end-to-end tests of the fleet: the parts of ESI and of the login that the program uses.
It has one fleet. A debug build of the program talks to it when LPS_TEST_SERVER is set."""

import base64, http.server, json, re, threading, time, urllib.parse, urllib.request

FIRST = 1000
PILOTS = [
    "Aria Voss",
    "Bram Kestrel",
    "Cyra Noll",
    "Dax Orrin",
    "Elin Marsh",
    "Finn Tarrow",
    "Gwen Holt",
    "Hale Brandt",
    "Iris Vane",
    "Joss Renner",
    "Kara Lind",
    "Lomo Quist",
    "Mira Sato",
    "Nils Ovar",
    "Orla Finch",
    "Pike Danner",
] + [f"Pilot {i}" for i in range(16, 256)]
SHIPS = {587: "Rifter", 588: "Vedmak", 589: "Leshak"}
SYSTEMS = {30000142: "Kino", 30000143: "Otela"}


def pid(name):
    return FIRST + PILOTS.index(name)


class FleetServer(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, inside=()):
        super().__init__(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server_port}"
        self.boss = FIRST
        self.wings = {10: [100]}
        self.rows = {}
        self.invites = {}
        self.calls = []
        self.broken = 0
        self.lock = threading.Lock()
        self.login = FIRST
        self.said = ""
        for n in inside:
            self.join(
                pid(n), dict(role="fleet_commander") if pid(n) == self.boss else {}
            )
        threading.Thread(target=self.serve_forever, daemon=True).start()

    def handle_error(self, *_):
        pass  # the program was closed in the middle

    def join(self, id, seat):
        wing = seat.get("wing_id", 10)
        joined = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        role = seat.get("role", "squad_member")
        if role == "fleet_commander":
            wing = -1
        squad = seat.get(
            "squad_id",
            self.wings[wing][0] if role in ("squad_member", "squad_commander") else -1,
        )
        self.rows[id] = dict(
            character_id=id,
            role=role,
            wing_id=wing,
            squad_id=squad,
            ship_type_id=587 + id % 3,
            solar_system_id=30000142 + id % 2,
            join_time=joined,
            takes_fleet_warp=True,
        )

    def accept(self, name):
        self.join(pid(name), self.invites.pop(pid(name)))

    def inside(self):
        return [PILOTS[i - FIRST] for i in sorted(self.rows)]

    def seat(self, name):
        r = self.rows[pid(name)]
        w = list(self.wings)
        return (
            r["role"],
            w.index(r["wing_id"]) if r["wing_id"] in w else -1,
            self.wings[r["wing_id"]].index(r["squad_id"]) if r["squad_id"] >= 0 else -1,
        )


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def reply(self, status, data=None):
        body = b"" if data is None else json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("X-Ratelimit-Limit", "3600/15m")
        self.end_headers()
        self.wfile.write(body)

    def handle_any(self):
        s = self.server
        path, _, query = self.path.partition("?")
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        m = self.command
        with s.lock:
            s.calls.append(f"{m} {path}")
            if s.broken == "slow":
                time.sleep(9)
            if s.broken:
                return self.reply(s.broken, dict(error="test"))
            if path == "/v2/oauth/authorize":
                return self.authorize(urllib.parse.parse_qs(query))
            if path == "/v2/oauth/token":
                form = urllib.parse.parse_qs(body.decode())
                id = int((form.get("refresh_token") or form["code"])[0].split()[1])
                claims = (
                    base64.urlsafe_b64encode(
                        json.dumps(
                            dict(sub=f"CHARACTER:EVE:{id}", name=PILOTS[id - FIRST])
                        ).encode()
                    )
                    .decode()
                    .rstrip("=")
                )
                return self.reply(
                    200,
                    dict(
                        access_token=f"x.{claims}.y",
                        refresh_token=f"token {id}",
                        expires_in=1199,
                    ),
                )
            data = json.loads(body) if body else None
            if path == "/universe/ids":
                low = [p.lower() for p in PILOTS]
                return self.reply(
                    200,
                    dict(
                        characters=[
                            dict(
                                id=FIRST + low.index(n.lower()),
                                name=PILOTS[low.index(n.lower())],
                            )
                            for n in data
                            if n.lower() in low
                        ]
                    ),
                )
            if path == "/universe/names":
                return self.reply(
                    200,
                    [
                        dict(
                            id=i,
                            name=SHIPS.get(i) or SYSTEMS.get(i) or PILOTS[i - FIRST],
                        )
                        for i in data
                    ],
                )
            if not self.headers.get("Authorization", "").startswith("Bearer x."):
                return self.reply(401, dict(error="no token"))
            if f := re.fullmatch(r"/characters/(\d+)/fleet", path):
                return (
                    self.reply(200, dict(fleet_id=77, fleet_boss_id=s.boss))
                    if int(f[1]) in s.rows
                    else self.reply(404, dict(error="no fleet"))
                )
            if path == "/fleets/77/members" and m == "GET":
                return self.reply(200, list(s.rows.values()))
            if path == "/fleets/77/members":
                s.invites[data["character_id"]] = data
                return self.reply(204)
            if f := re.fullmatch(r"/fleets/77/members/(\d+)", path):
                if m == "DELETE":
                    s.rows.pop(int(f[1]), None)
                else:
                    old = s.rows[int(f[1])]
                    s.join(int(f[1]), data)
                    s.rows[int(f[1])]["join_time"] = old["join_time"]
                return self.reply(204)
            if path == "/fleets/77/wings" and m == "GET":
                return self.reply(
                    200,
                    [
                        dict(id=w, name="", squads=[dict(id=q, name="") for q in qs])
                        for w, qs in s.wings.items()
                    ],
                )
            if path == "/fleets/77/wings":
                w = max(s.wings) + 1
                s.wings[w] = []
                return self.reply(201, dict(wing_id=w))
            if f := re.fullmatch(r"/fleets/77/wings/(\d+)/squads", path):
                q = int(f[1]) * 10 + len(s.wings[int(f[1])])
                s.wings[int(f[1])].append(q)
                return self.reply(201, dict(squad_id=q))
            self.reply(404, dict(error=f"{m} {path}"))

    do_GET = do_POST = do_PUT = do_DELETE = handle_any

    def authorize(self, q):
        """The login page: the character `login` agrees at once."""
        s = self.server

        def back():
            s.said = (
                urllib.request.urlopen(
                    f"{q['redirect_uri'][0].replace('localhost', '127.0.0.1')}?code=code%20{s.login}&state={q['state'][0]}",
                    timeout=20,
                )
                .read()
                .decode()
            )

        threading.Thread(target=back, daemon=True).start()
        self.reply(200)
