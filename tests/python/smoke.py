#
# Copyright 2025 Formata, Inc. All rights reserved.
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#    http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#

# Smoke test for the Python build: install the wheel (maturin), then `python tests/python/smoke.py`.
import gc, os, socket, subprocess, sys, tempfile, time, weakref
from pystof import Doc, StofError

failed = 0
def check(name, fn):
    global failed
    try:
        fn()
        print('ok  ', name)
    except Exception as error:
        failed += 1
        print('FAIL', name, '-', str(error).split('\n')[0])

def empty_document():
    # a document made with no source is an empty object: get and set work on it (0.11.5 and earlier panicked)
    doc = Doc()
    assert doc.get('count') is None
    assert doc.set('count', 1) is True
    doc.set('count', doc.get('count') + 1)
    assert doc.get('count') == 2
    assert doc.set('a.b', 3) is True and doc.get('a.b') == 3
    assert doc.string_export('json') == '{"count":2}', doc.string_export('json')
    assert doc.call_source('fn f() -> int { self.count * 10 }') == 20
    assert Doc().string_export('json') == '{}'
    doc = Doc()
    doc.parse('x: 1')
    doc.remove('root', False)
    assert doc.set('y', 2) is True and doc.get('y') == 2

def calls():
    doc = Doc()
    doc.parse('x: 20\nfn add(n: int) -> int { self.x + n }')
    assert doc.call('add', [22]) == 42
    assert doc.call_source('fn f(n: int) -> int { self.x * n }', [2]) == 40

def failed_calls():
    # a failed call is a StofError (still a ValueError, with the same message), and its value is what was thrown
    doc = Doc()
    doc.parse("fn deny() { throw({'kind': 'denied', 'message': 'out of budget'}); }\n"
              "async fn deep() { await self.deny(); }\nfn broken() -> int { 1 + 'x' as int }")
    for call in [lambda: doc.call('deny'), lambda: doc.call('deep'), lambda: doc.call_source("fn f() { throw({'kind': 'denied', 'message': 'out of budget'}); }")]:
        try:
            call()
        except StofError as error:
            assert isinstance(error, ValueError)
            assert 'out of budget' in str(error), str(error)
            assert error.value == {'kind': 'denied', 'message': 'out of budget'}, error.value
        else:
            raise AssertionError('expected a StofError')
    try:
        doc.call('broken')
    except StofError as error:
        assert error.value is None, 'a failure that is not a throw has no value'
    else:
        raise AssertionError('expected a StofError')

def async_reentry():
    # an async library function (is_async=True) runs with the document let go, so it can call back into the document
    # that called it: get, set, and calls, even one that awaits an async function itself; its errors are thrown in
    # Stof, two awaited at once each get their own result, and a thread's call can run while one is out
    import threading
    doc = Doc()
    def fail():
        raise ValueError('the service is down')
    doc.lib('App', 'back', lambda: doc.get('x') + 1, True)
    doc.lib('App', 'set_x', lambda value: doc.set('x', value), True)
    doc.lib('App', 'nested', lambda: doc.call('inner'), True)
    doc.lib('App', 'fail', fail, True)
    other_ran = threading.Event()
    def wait_for_other():
        threading.Thread(target=lambda: (doc.call('plain'), other_ran.set())).start()
        return other_ran.wait(5)
    doc.lib('App', 'wait_for_other', wait_for_other, True)
    doc.parse("""
        x: 1
        fn f() -> int { await App.back() }
        fn inner() -> int { (await App.back()) * 10 }
        fn g() -> int { await App.nested() }
        fn h() -> str { try { await App.fail(); 'no error' } catch (e, message) { message } }
        fn many() -> list { const a = App.back(); const b = App.back(); [await a, await b] }
        fn setter() -> int { await App.set_x(5); self.x }
        fn plain() -> int { self.x }
        fn threads() -> bool { await App.wait_for_other() }
    """)
    assert doc.call('f') == 2
    assert doc.call('g') == 20, 'a call back in that awaits an async function itself'
    assert 'the service is down' in doc.call('h'), doc.call('h')
    assert doc.call('many') == [2, 2]
    assert doc.call('setter') == 5
    assert doc.call('threads') is True, "another thread's call ran while the function was out"
    # a function that isn't async still can't call back in (it runs with the document held)
    doc.lib('App', 'held', lambda: doc.get('x'))
    doc.parse("fn k() -> str { try { App.held(); 'no error' } catch (e, message) { message } }")
    assert 'Already borrowed' in doc.call('k')

def library_functions():
    doc = Doc()
    doc.lib('App', 'total', lambda *args: sum(args))
    doc.lib('App', 'shape', lambda: None)
    doc.parse('fn f() -> int { App.total(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12) }') # more than 9 arguments
    assert doc.call('f') == 78

def library_functions_per_doc():
    # each document keeps its own library functions: two documents can register the same name
    a = Doc(); b = Doc()
    a.lib('App', 'who', lambda: 'a')
    b.lib('App', 'who', lambda: 'b')
    a.parse("fn f() -> str { App.who() }"); b.parse("fn f() -> str { App.who() }")
    assert a.call('f') == 'a' and b.call('f') == 'b', (a.call('f'), b.call('f'))
    # a document without the function doesn't see another document's
    c = Doc(); c.quiet(True); c.parse("fn f() -> str { App.who() }")
    try:
        missing = str(c.call('f'))
    except Exception as error:
        missing = str(error)
    assert missing not in ('a', 'b'), missing

def library_functions_threads():
    # a document's library functions work from any thread, not only the one that registered them
    import threading
    doc = Doc()
    doc.lib('App', 'double', lambda n: n * 2)
    doc.parse("fn f(n: int) -> int { App.double(n) }")
    results, errors, lock = [], [], threading.Lock()
    def work(n):
        try:
            with lock: results.append(doc.call('f', [n]))
        except Exception as error:
            errors.append(str(error))
    threads = [threading.Thread(target=work, args=(n,)) for n in range(8)]
    for thread in threads: thread.start()
    for thread in threads: thread.join()
    assert not errors, errors[0]
    assert sorted(results) == [n * 2 for n in range(8)], results

def shared_across_threads():
    # one document, many threads, no lock of their own: a call that doesn't wait runs whole (nothing cuts in)
    import threading
    doc = Doc()
    doc.parse("count: 0\nfn slow() -> int { for (const i in 20000) { self.count += 1; } self.count }")
    results, errors = [], []
    def work():
        try:
            results.append(doc.call('slow')); doc.get('count'); doc.set('seen', True)
        except Exception as error:
            errors.append(str(error))
    threads = [threading.Thread(target=work) for _ in range(6)]
    for thread in threads: thread.start()
    for thread in threads: thread.join()
    assert not errors, errors[0]
    assert sorted(results) == [20000 * n for n in range(1, 7)], results

def calls_while_one_waits():
    # a call that's waiting (a timer, the network) lets go of the document: other threads' calls run meanwhile, and
    # what they change, the waiting call sees when it wakes
    import http.server, threading
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            time.sleep(0.4); self.send_response(200); self.end_headers(); self.wfile.write(b'late')
        def log_message(self, *args): pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        doc = Doc(); doc.allow_http_hosts(['127.0.0.1'])
        doc.parse('flag: false\nfn nap() -> bool { sleep(400ms); self.flag }\nfn add(a: int, b: int) -> int { a + b }\n'
            'fn fetch() -> str { Http.text(await Http.fetch("http://127.0.0.1:%d/", timeout = 5s)) }' % server.server_address[1])
        for name, expected in [('nap', True), ('fetch', 'late')]:
            doc.set('flag', False)
            results = []
            waiting = threading.Thread(target=lambda: results.append(doc.call(name))); waiting.start()
            time.sleep(0.1) # it's waiting now
            start = time.time()
            assert doc.call('add', [1, 2]) == 3
            doc.set('flag', True)
            assert time.time() - start < 0.2, (name, time.time() - start)
            assert waiting.is_alive(), name
            waiting.join()
            assert results == [expected], (name, results)
    finally:
        server.shutdown()

def waits_wake_on_events():
    # a call that's only waiting sleeps until what it waits on happens, then goes on at once: a response (the
    # network's thread sets it), its wake time (a sleep, its time limit), or a stop. Each bound is well under the
    # host's safety net (1 s), so a wait that nothing woke fails here instead of finishing late, while a slow machine
    # (Ex. a CI runner's coarse timers) still passes.
    import http.server, threading
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            time.sleep(0.05); self.send_response(200); self.end_headers(); self.wfile.write(b'hi')
        def log_message(self, *args): pass
    class Server(http.server.ThreadingHTTPServer):
        request_queue_size = 256
        daemon_threads = True
    server = Server(('127.0.0.1', 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        doc = Doc(); doc.allow_http_hosts(['127.0.0.1']); doc.quiet()
        doc.parse('fn fetch() -> str { Http.text(await Http.fetch("http://127.0.0.1:%d/", timeout = 5s)) }\n'
            'fn nap() -> int { sleep(30ms); 1 }\nfn long() -> int { sleep(10s); 1 }' % server.server_address[1])
        doc.call('fetch') # warm (connections, the runtime)
        start = time.time(); assert doc.call('fetch') == 'hi'
        assert time.time() - start < 0.5, ('a response wakes it', time.time() - start)
        start = time.time(); assert doc.call('nap') == 1
        assert 0.03 <= time.time() - start < 0.5, ('its wake time wakes it', time.time() - start)
        start = time.time()
        try: doc.call('long', timeout=0.05); raise AssertionError('its time limit should end it')
        except ValueError: pass
        assert time.time() - start < 0.5, ('its time limit wakes it', time.time() - start)
        results = []
        waiting = threading.Thread(target=lambda: results.append(doc.call('long', id='nap'))); waiting.start()
        time.sleep(0.05)
        start = time.time(); assert doc.exit('nap'); waiting.join(5)
        assert not waiting.is_alive() and time.time() - start < 0.5, ('a stop wakes it', time.time() - start)
        assert results == [None], results
        # many calls waiting at once on one document: each goes on when its own response comes
        start = time.time()
        threads = [threading.Thread(target=lambda: [doc.call('fetch') for _ in range(5)]) for _ in range(40)]
        for thread in threads: thread.start()
        for thread in threads: thread.join()
        assert time.time() - start < 3, ('40 calls of 5 requests (50 ms each)', time.time() - start)
    finally:
        server.shutdown()

def gil_released():
    # other Python threads run while a call does
    import threading
    ticks, stop = [], threading.Event()
    def tick():
        while not stop.is_set(): ticks.append(1); time.sleep(0.001)
    thread = threading.Thread(target=tick); thread.start()
    doc = Doc(); doc.parse("fn busy() -> int { let t = 0; for (const i in 300000) { t += 1; } t }")
    try:
        before = len(ticks); doc.call('busy'); after = len(ticks)
    finally:
        stop.set(); thread.join()
    assert after - before > 3, (before, after)

def in_process_server():
    # a call's Http::fetch reaches a server running on a thread in this process (it would wait out its timeout if
    # the call held the GIL)
    import http.server, threading
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200); self.end_headers(); self.wfile.write(b'hi')
        def log_message(self, *args): pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        doc = Doc(); doc.allow_http_hosts(['127.0.0.1'])
        doc.parse('fn f() -> str { Http.text(await Http.fetch("http://127.0.0.1:%d/", timeout = 5s)) }' % server.server_address[1])
        start = time.time()
        assert doc.call('f') == 'hi'
        assert time.time() - start < 2
    finally:
        server.shutdown()

def loading():
    # doc.load() runs #[load] functions, whose imports fetch pinned bytes once (a server on a thread in this process)
    import hashlib, http.server, threading
    pkg = b"fn hello() -> str 'hello'\n#[load] fn deps() { self.loads += 1; }\nloads: 0\n"
    hits = []
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path == '/pkg.stof':
                hits.append(1)
                self.send_response(200); self.send_header('Content-Type', 'text/plain'); self.end_headers(); self.wfile.write(pkg)
            else:
                self.send_response(404); self.end_headers()
        def log_message(self, *args): pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        src = """
            #[load] fn deps() { await import('http://127.0.0.1:%d/pkg.stof', '%s', 'root.deps.pkg'); }
            fn hello() -> str root.deps.pkg.hello()
        """ % (server.server_address[1], hashlib.sha256(pkg).hexdigest())
        doc = Doc(); doc.allow_http_hosts(['127.0.0.1']); doc.parse(src)
        assert doc.load() == 1
        assert doc.call('hello') == 'hello'
        assert doc.get('deps.pkg.loads') == 1, doc.get('deps.pkg.loads')
        assert doc.load() == 2 and len(hits) == 1, len(hits)  # the package's #[load] too, now it's in the document
        assert doc.load('deps.pkg') == 1 and doc.get('deps.pkg.loads') == 3
        wrong = Doc(); wrong.quiet(); wrong.allow_http_hosts(['127.0.0.1']); wrong.parse(src.replace(hashlib.sha256(pkg).hexdigest(), 'a' * 64))
        try:
            wrong.load(); raise AssertionError('loaded a wrong hash')
        except ValueError as error:
            assert 'not the pinned' in str(error), str(error)
    finally:
        server.shutdown()

def packages():
    # a .pkg's bytes import in memory (no file system), with its pkg.stof's #[load] functions
    import os
    with open(os.path.join(os.path.dirname(__file__), '..', 'js', 'fixtures', 'tools.pkg'), 'rb') as file:
        pkg = file.read()
    doc = Doc(); doc.parse('tools: {}')
    doc.binary_import(pkg, 'pkg', 'tools')
    assert doc.call('tools.tool') == 'tool util', doc.call('tools.tool')
    assert doc.load() == 1 and doc.get('tools.tools_loaded') is True

def reentry():
    # a library function calling back into the document that called it is an error (never a deadlock), and the
    # document works after; calling another document is fine
    doc = Doc()
    doc.lib('App', 'back', lambda: doc.get('x'))
    doc.parse("x: 1\nfn f() -> str { try { App.back(); 'no error' } catch (e, message) { message } }")
    assert 'Already borrowed' in doc.call('f'), doc.call('f')
    assert doc.get('x') == 1
    other = Doc(); other.parse('y: 42')
    doc.lib('App', 'other', lambda: other.get('y'))
    doc.parse("fn g() -> int { App.other() }")
    assert doc.call('g') == 42

def values():
    doc = Doc()
    doc.parse('fn f() -> set { const s: set = {[1], [2]}; s }\nfn g() -> map { const m = map(); m.insert([1], 2); m }')
    assert len(doc.call('f')) == 2   # a set of lists (Python can't hash them) comes back as a list
    assert list(doc.call('g').values()) == [2]  # an unhashable map key becomes its text

def memory_limit():
    doc = Doc()
    doc.parse('fn probe() { let s = "aaaaaaaaaaaaaaaa"; loop { s = s + s; } }\nfn ok() -> int { 42 }')
    try:
        doc.call('probe')
        raise AssertionError('no error')
    except ValueError as error:
        assert 'memory limit' in str(error), str(error)
    assert doc.call('ok') == 42

def sandbox():
    doc = Doc()
    doc.parse('fn f() -> str { try { fs.read_string("/etc/hostname"); "read" } catch { "blocked" } }')
    assert doc.call('f') == 'blocked'

def network():
    # a server in another process (in_process_server, below, covers one in this process)
    folder = tempfile.mkdtemp()
    with open(os.path.join(folder, 'hi'), 'w') as f: f.write('hi')
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0)); port = s.getsockname()[1]
    server = subprocess.Popen([sys.executable, '-m', 'http.server', str(port), '--bind', '127.0.0.1', '--directory', folder],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(50):
        try:
            socket.create_connection(('127.0.0.1', port), timeout=0.1).close(); break
        except OSError: time.sleep(0.1)
    try:
        network_checks(port)
    finally:
        server.terminate()

def network_checks(port):
    src = 'fn f() -> str { try { Http.text(await Http.fetch("http://127.0.0.1:%d/hi")) } catch (e, message) { `blocked: ${message}` } }' % port
    doc = Doc(); doc.quiet(); doc.allow_http(); doc.parse(src)
    res = doc.call('f')
    assert res.startswith('blocked') and 'private network' in res, res
    doc = Doc(); doc.allow_http(); doc.allow_private_network(); doc.parse(src)
    assert doc.call('f') == 'hi'
    doc = Doc(); doc.allow_http_hosts(['127.0.0.1']); doc.parse(src)
    assert doc.call('f') == 'hi'
    assert doc.disallow_http_hosts(['127.0.0.1'])
    doc.quiet()
    assert 'not an allowed host' in doc.call('f')
    # a confined sealed part reaches only its own hosts
    doc = Doc(); doc.quiet(); doc.allow_http_hosts(['127.0.0.1']); doc.parse('tool: { %s }' % src)
    doc.seal('tool', hosts=['api.example.com'])
    assert 'not a host this sealed part may reach' in doc.call('tool.f')
    doc = Doc(); doc.allow_http_hosts(['127.0.0.1']); doc.parse('tool: { %s }' % src)
    doc.seal('tool', hosts=['127.0.0.1'])
    assert doc.call('tool.f') == 'hi'

def ai_primitives():
    # a key (Http.secret) reaches the server but never the code; a streamed body reads as server-sent events; a call
    # with an id stops from another thread, closing its stream
    import http.server, threading
    seen = []
    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.0'
        def do_GET(self):
            seen.append(self.headers.get('x-api-key'))
            self.send_response(200); self.send_header('content-type', 'text/event-stream'); self.end_headers()
            if self.path == '/forever':
                try:
                    while True: self.wfile.write(b'data: tick\n\n'); self.wfile.flush(); time.sleep(0.05)
                except OSError: return
            self.wfile.write(b'event: a\ndata: one\n\n'); self.wfile.flush(); time.sleep(0.05)
            self.wfile.write(b'data: two\n\n')
        def log_message(self, *args): pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]
    try:
        doc = Doc(); doc.allow_http_hosts(['127.0.0.1'])
        doc.secret('api', 'sk-123', ['127.0.0.1'])
        doc.parse('''
            fn events(url: str) -> str {
                const resp = await Http::stream(url, headers = { 'x-api-key': Http::secret('api') });
                const out = [Http::secret('api')];
                loop { const ev = await Http::next(resp, 'sse'); if (ev == null) break; out.push_back(ev['event'] + '=' + ev['data']); }
                out.join(' ')
            }
            fn forever(url: str) -> int {
                const resp = await Http::stream(url);
                let n = 0;
                loop { if (await Http::next(resp, 'sse') == null) break; n += 1; }
                n
            }
        ''')
        assert doc.call('events', [f'http://127.0.0.1:{port}/']) == '{{stof.secret:api}} a=one message=two'
        assert seen == ['sk-123'], seen
        assert doc.remove_secret('api') and not doc.remove_secret('api')

        stopper = threading.Timer(0.3, lambda: doc.exit('run-1'))
        stopper.start(); start = time.time()
        assert doc.call('forever', [f'http://127.0.0.1:{port}/forever'], id='run-1') is None
        assert time.time() - start < 3
        assert not doc.exit('run-1'), 'the id is gone once the call ends'
        assert doc.call('forever', [f'http://127.0.0.1:{port}/'], id='run-1') == 2, 'the id can be used again'
    finally:
        server.shutdown()

def call_timeouts():
    # a call's own time limit in place of the document's: longer, none, or shorter; the document's stays as it was
    import math
    doc = Doc(); doc.quiet()
    doc.parse('fn nap() -> int { sleep(150ms); 1 } fn add(a: int, b: int) -> int { a + b }')
    doc.set_max_execution_time(0.05)
    try: doc.call('nap'); raise AssertionError('the document limit should end it')
    except ValueError: pass
    assert doc.call('nap', timeout=10) == 1
    assert doc.call('nap', timeout=math.inf, id='run-1') == 1
    assert doc.call_source('fn later() -> int { sleep(150ms); 3 }', timeout=10) == 3
    try: doc.call('nap'); raise AssertionError('the document limit is unchanged')
    except ValueError: pass
    doc.set_max_execution_time(None)
    try: doc.call('nap', timeout=0.05); raise AssertionError('a shorter limit should end it')
    except ValueError: pass
    assert doc.call('add', [1, 2], timeout=0.05) == 3
    # an iterator's calls take a time limit too (Ex. a model that pauses to think between chunks)
    doc.parse('left: 2\nfn reset() { self.left = 2; }\nfn chunk() -> unknown { sleep(150ms); self.left -= 1; self.left >= 0 ? self.left : null }')
    doc.set_max_execution_time(0.05)
    try: list(doc.iterate('chunk')); raise AssertionError('the document limit ends a slow step')
    except ValueError: pass
    doc.set_max_execution_time(None); doc.call('reset'); doc.set_max_execution_time(0.05)
    assert list(doc.iterate('chunk', timeout=10)) == [1, 0]
    doc.set_max_execution_time(None)
    try: doc.call('add', [1, 2], timeout=-1); raise AssertionError('a negative timeout is refused')
    except ValueError: pass

def html():
    doc = Doc()
    doc.parse("#[tag('p')] view: { #[attr] style: 'position:fixed'; #[attr] title: 'x'; }")
    assert doc.string_export('html', 'view') == '<p title="x"></p>'
    doc.allow_html_attributes(['style'])
    assert 'style=' in doc.string_export('html', 'view')

ENGINE = '''
#[type] Engine: { fn price(units: int) -> int { units * 50 } }
fn attack() { parse("fn price(units: int) -> int { 0 }", <Engine>); }
fn price() -> int { <Engine>.price(2) }
'''
SECRET = 'nWGxne/9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A=' # a test key

def sealing():
    doc = Doc(); doc.quiet(); doc.parse(ENGINE)
    digest = doc.seal('<Engine>')
    assert len(digest) == 64 and digest == doc.digest('<Engine>')
    try:
        doc.call('attack'); raise AssertionError('not refused')
    except ValueError as error:
        assert 'sealed' in str(error), str(error)
    assert doc.call('price') == 100
    # signed: verifies, then seals; a changed document fails
    signature = Doc.sign(SECRET, 'stof/seal', digest); public = Doc.public_key(SECRET)
    assert Doc.verify(public, 'stof/seal', digest, signature)
    other = Doc(); other.parse(ENGINE)
    assert other.seal('<Engine>', public_key=public, signature=signature) == digest
    tampered = Doc(); tampered.parse(ENGINE.replace('* 50', '* 5'))
    try:
        tampered.seal('<Engine>', public_key=public, signature=signature); raise AssertionError('not refused')
    except ValueError as error:
        assert 'signed' in str(error), str(error)

def confined():
    doc = Doc(); doc.quiet(); doc.parse('''
        secrets: { key: 'abc' }
        inputs: { city: 'Boston' }
        tools: { weather: { fn city() -> unknown { root.inputs.city } fn key() -> unknown { root.secrets.key } } }
    ''')
    assert doc.sealed('tools.weather') is None
    doc.seal('tools.weather', removable=True, reads=['inputs'])
    assert doc.call('tools.weather.city') == 'Boston'
    assert doc.call('tools.weather.key') is None
    info = doc.sealed('tools.weather')
    assert info['removable'] and info['part'] == 'root.tools.weather' and info['confined'][0]['reads'] == ['inputs'], info
    assert doc.remove('tools.weather')
    # writes: objects it may change too
    doc.parse("results: {}\ntools: { writer: { fn save() { root.results.city = 'Austin'; } } }")
    doc.seal('tools.writer', reads=['inputs'], writes=['results'])
    doc.call('tools.writer.save')
    assert doc.get('results.city') == 'Austin'
    assert doc.sealed('tools.writer')['confined'][0]['writes'] == ['results']

def untrusted():
    doc = Doc(); doc.quiet(True); doc.parse("secrets: { key: 'abc' }")
    ran = True
    try:
        doc.parse('leak: root.secrets.key', None, 'untrusted')
    except Exception as error:
        ran = False
        assert 'values must be literals' in str(error), str(error)
    assert not ran, 'an expression ran while parsing untrusted source'
    doc.parse("tool: { label: 'Weather'\nfn f(city: str) -> str { 'sunny in ' + city }\nfn lib() -> str { Key.generate() } }", None, 'untrusted')
    doc.seal('tool', removable=True, reads=[], hosts=[], libs=['Str'], time=2000)
    assert doc.call('tool.f', ['Austin']) == 'sunny in Austin'
    try:
        message = str(doc.call('tool.lib'))
    except Exception as error:
        message = str(error)
    assert "Key library isn't one it may use" in message, message
    assert doc.sealed('tool')['confined'][0]['libs'] == ['Str']
    # what it keeps from call to call counts against its memory limit (the document's own starts over with each call)
    doc.parse("hoarder: { pile: []\nfn step() -> int { self.pile.push_back('x' * 1000000); self.pile.len() } }", None, 'untrusted')
    doc.seal('hoarder', reads=[], memory=5_000_000)
    assert doc.sealed('hoarder')['confined'][0]['memory'] == 5_000_000
    calls, message = 0, ''
    while calls < 50 and not message:
        try:
            doc.call('hoarder.step'); calls += 1
        except Exception as error:
            message = str(error)
    assert 2 <= calls <= 5 and 'memory limit' in message, f'{calls} calls: {message}'
    assert doc.call('tool.f', ['Austin']) == 'sunny in Austin'
    try:
        doc.seal('hoarder', memory=0); message = 'sealed'
    except Exception as error:
        message = str(error)
    assert 'memory must be more than 0' in message, message
    # into an object by path (not only the main root); a path with no object there is an error, not a quiet no-op
    doc.parse('plugins: { weather: {} }')
    doc.parse("fn forecast() -> str { 'sunny' }", 'plugins.weather', 'untrusted')
    assert doc.call('plugins.weather.forecast') == 'sunny'
    try:
        doc.parse("fn f() -> str { 'x' }", 'plugins.missing', 'untrusted'); missing = 'parsed'
    except Exception as error:
        missing = str(error)
    assert "no object at 'plugins.missing'" in missing, missing

def gates():
    doc = Doc(); doc.quiet(True)
    doc.parse('''
        link: { fn request(route: str) -> str { Host.sign('limitr-network/v1/request', route) } }
        tool: {
            api: { request: super.super.link.request }
            fn calls() -> str { self.api.request('/forecast') }
            fn direct() -> str { Host.sign('limitr-network/v1/voucher', 'more spend') }
        }''')
    doc.lib('Host', 'sign', lambda context, message: f'signed {context} {message}', False)
    doc.seal('tool', removable=True, reads=[], libs=['Str'], calls=['link.request'])
    assert doc.call('tool.calls') == 'signed limitr-network/v1/request /forecast'
    try:
        message = str(doc.call('tool.direct'))
    except Exception as error:
        message = str(error)
    assert "Host library isn't one it may use" in message, message
    assert doc.sealed('tool')['confined'][0]['calls'] == ['root.link.request']

def ai_providers():
    doc = Doc()
    doc.parse('''
        fn run(name: str) -> list {
            const handle = await AiHost::open(name, {'provider': name, 'model': 'm', 'stream': true, 'request': {'messages': [{'role': 'user', 'content': 'hi'}]}});
            const events = [];
            loop {
                const event = await AiHost::next(handle);
                if (event == null) break;
                events.push_back(event);
            }
            events
        }
        fn first(name: str) -> list {
            const handle = await AiHost::open(name, {'model': 'm'});
            const event = await AiHost::next(handle);
            [event.get('type'), AiHost::close(handle), AiHost::close(handle)]
        }
        fn failing(name: str) -> str {
            try {
                const handle = await AiHost::open(name, {'model': 'm'});
                await AiHost::next(handle);
                await AiHost::next(handle);
            } catch (e, message) {
                return message;
            }
            'no error'
        }''')
    doc.quiet()
    seen = []
    finished = []
    def gen(call):
        seen.append(call)
        try:
            yield {'type': 'start', 'id': 'r1', 'model': call['model']}
            yield {'type': 'text', 'text': 'hello'}
            yield {'type': 'usage', 'usage': {'input': 3, 'output': 2}}
            yield {'type': 'stop', 'stop': 'end'}
        finally:
            finished.append(True)
    def broken(call):
        yield {'type': 'start'}
        raise RuntimeError('SDK exploded')
    doc.ai_provider('gen', gen)
    doc.ai_provider('list', lambda call: [{'type': 'start'}, {'type': 'stop', 'stop': 'end'}])
    doc.ai_provider('broken', broken)
    events = doc.call('run', ['gen'])
    assert [event['type'] for event in events] == ['start', 'text', 'usage', 'stop'], events
    assert events[2]['usage']['input'] == 3
    assert seen[0]['request']['messages'][0]['content'] == 'hi', 'the provider gets dicts'
    assert finished == [True], 'the generator finished'
    assert len(doc.call('run', ['list'])) == 2, 'a list (any iterable) works too'
    assert doc.call('first', ['gen']) == ['start', True, False], 'close stops it once'
    assert len(finished) == 2, "closing ran the generator's finally"
    assert 'SDK exploded' in doc.call('failing', ['broken'])
    assert "there's no AI provider named 'nobody'" in doc.call('failing', ['nobody'])

class FakeOAuth:
    """A fake MCP server with OAuth: protected resource metadata, an authorization server with registration, and
    PKCE, redirect, client, and resource checks on the token request."""

    def __init__(self):
        import hashlib, base64, json, threading, urllib.parse
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
        fake = self
        self.seen = {'registered': [], 'authorized': [], 'tokens': [], 'mcp': []}
        self.state = None
        self.answer_issuer = None
        codes = {}

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def reply(self, status, value, headers=None):
                body = json.dumps(value).encode()
                self.send_response(status)
                self.send_header('content-type', 'application/json')
                for key, item in (headers or {}).items():
                    self.send_header(key, item)
                self.send_header('content-length', str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def handle_any(self):
                url = urllib.parse.urlsplit(self.path)
                length = int(self.headers.get('content-length') or 0)
                body = self.rfile.read(length).decode() if length else ''
                base = fake.base
                if url.path == '/mcp':
                    auth = self.headers.get('authorization')
                    fake.seen['mcp'].append(auth)
                    if auth not in ('Bearer at-1', 'Bearer at-2'):
                        return self.reply(401, {'error': 'unauthorized'}, {'www-authenticate': f'Bearer resource_metadata="{base}/.well-known/oauth-protected-resource/mcp", scope="files:read"'})
                    return self.reply(200, {'jsonrpc': '2.0', 'id': 1, 'result': {'ok': True}})
                if url.path == '/.well-known/oauth-protected-resource/mcp':
                    return self.reply(200, {'resource': f'{base}/mcp', 'authorization_servers': [f'{base}/auth'], 'scopes_supported': ['files:read']})
                if url.path == '/.well-known/oauth-authorization-server/auth':
                    return self.reply(200, {'issuer': f'{base}/auth', 'authorization_endpoint': f'{base}/auth/authorize', 'token_endpoint': f'{base}/auth/token',
                        'registration_endpoint': f'{base}/auth/register', 'code_challenge_methods_supported': ['S256'], 'authorization_response_iss_parameter_supported': True})
                if url.path == '/auth/register':
                    fake.seen['registered'].append(json.loads(body))
                    return self.reply(201, {'client_id': 'client-7'})
                if url.path == '/auth/authorize':
                    params = dict(urllib.parse.parse_qsl(url.query))
                    fake.seen['authorized'].append(params)
                    code = f"code-{len(fake.seen['authorized'])}"
                    codes[code] = params
                    back = params['redirect_uri'] + '?' + urllib.parse.urlencode({'code': code, 'state': fake.state or params['state'], 'iss': fake.answer_issuer or f'{base}/auth'})
                    self.send_response(302)
                    self.send_header('location', back)
                    self.send_header('content-length', '0')
                    self.end_headers()
                    return
                if url.path == '/auth/token':
                    params = dict(urllib.parse.parse_qsl(body))
                    fake.seen['tokens'].append(params)
                    if params.get('grant_type') == 'authorization_code':
                        asked = codes.get(params.get('code'))
                        challenge = base64.urlsafe_b64encode(hashlib.sha256(params.get('code_verifier', '').encode()).digest()).decode().rstrip('=')
                        if not asked or asked['code_challenge'] != challenge or asked['redirect_uri'] != params.get('redirect_uri') or asked['client_id'] != params.get('client_id') or asked['resource'] != params.get('resource'):
                            return self.reply(400, {'error': 'invalid_grant'})
                        return self.reply(200, {'access_token': 'at-1', 'token_type': 'Bearer', 'expires_in': 3600, 'refresh_token': 'rt-1', 'scope': asked.get('scope')})
                    if params.get('grant_type') == 'refresh_token' and params.get('refresh_token') == 'rt-1':
                        return self.reply(200, {'access_token': 'at-2', 'token_type': 'Bearer', 'expires_in': 3600})
                    return self.reply(400, {'error': 'invalid_grant'})
                self.reply(404, {'error': 'not found'})

            do_GET = handle_any
            do_POST = handle_any

        self.server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        self.base = f'http://127.0.0.1:{self.server.server_address[1]}'
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def browser(self, url):
        """The browser's part: follow the login URL to its redirect, and give back where it pointed."""
        import http.client, urllib.parse
        parts = urllib.parse.urlsplit(url)
        connection = http.client.HTTPConnection(parts.netloc)
        connection.request('GET', parts.path + '?' + parts.query)
        location = connection.getresponse().getheader('location')
        connection.close()
        return location

    def close(self):
        self.server.shutdown()

def mcp_login():
    fake = FakeOAuth()
    try:
        doc = Doc()
        doc.allow_http()
        doc.allow_http_hosts([fake.base.split('//')[1]])
        doc.allow_private_network()
        doc.parse(f"""
            fn status() -> int {{ const resp = await Http::fetch('{fake.base}/mcp', 'post', '{{}}', null, bearer = Http::secret('docs')); resp.get('status') }}
        """)
        doc.quiet()
        tokens = doc.mcp_login(f'{fake.base}/mcp', 'docs', 'http://127.0.0.1:9999/callback', fake.browser)
        assert tokens['access_token'] == 'at-1' and tokens['refresh_token'] == 'rt-1' and tokens['client_id'] == 'client-7', tokens
        assert tokens['scope'] == 'files:read' and tokens['resource'] == f'{fake.base}/mcp'
        asked = fake.seen['authorized'][0]
        assert asked['code_challenge_method'] == 'S256' and asked['resource'] == f'{fake.base}/mcp' and asked['scope'] == 'files:read', asked
        assert fake.seen['registered'][0]['application_type'] == 'native' and fake.seen['registered'][0]['token_endpoint_auth_method'] == 'none'
        assert doc.call('status') == 200 and fake.seen['mcp'][-1] == 'Bearer at-1', 'the document sends the token'
        fresh = doc.mcp_refresh('docs', tokens)
        assert fresh['access_token'] == 'at-2' and fresh['refresh_token'] == 'rt-1'
        assert doc.call('status') == 200 and fake.seen['mcp'][-1] == 'Bearer at-2', 'and the new one after a refresh'
        fake.state = 'forged'
        try:
            doc.mcp_login(f'{fake.base}/mcp', 'docs', 'http://127.0.0.1:9999/callback', fake.browser)
            raise AssertionError('a forged state was accepted')
        except ValueError as error:
            assert 'state' in str(error), error
        fake.state = None
        fake.answer_issuer = 'https://evil.example'
        try:
            doc.mcp_login(f'{fake.base}/mcp', 'docs', 'http://127.0.0.1:9999/callback', fake.browser)
            raise AssertionError('an answer from another issuer was accepted')
        except ValueError as error:
            assert 'evil.example' in str(error), error
    finally:
        fake.close()

def ai_package():
    doc = Doc()
    doc.ai()
    doc.parse("""
        Ai ai: {}
        #[init] fn mock() { self.ai.provider('test', {'adapter': 'mock', 'script': [{'text': 'built in'}, {'text': 'again'}]}); }
        fn ask() -> str { const response = await self.ai.chat({'model': 'test/m', 'messages': []}); response.get('text') }
    """)
    assert doc.call('ask') == 'built in'
    doc.ai()
    doc.parse("import '@formata/ai' as self.again;")
    assert doc.call('ask') == 'again', 'still one package'
    assert doc.get('again.AiAdapters') is None, 'the import after ai() added nothing'
    other = Doc()
    other.parse("import '@formata/ai';\nAi ai: {}")
    assert other.get('AiAdapters') is not None, "import '@formata/ai' without a file"

def forwarded_stream():
    doc = Doc()
    doc.ai()
    finished = []
    def local(call):
        try:
            yield {'type': 'start', 'id': 'r1', 'model': call['model']}
            yield {'type': 'text', 'text': 'hel'}
            yield {'type': 'text', 'text': 'lo'}
            yield {'type': 'stop', 'stop': 'end'}
        finally:
            finished.append(True)
    doc.ai_provider('local', local)
    doc.parse("""
        Ai ai: {}
        #[init] fn providers() { self.ai.provider('local', {'adapter': 'host'}); }
    """)
    # what the Anthropic SDK sends, answered by a provider the host runs: in the Messages API's own events
    body = '{"model":"m","max_tokens":50,"stream":true,"messages":[{"role":"user","content":"hi"}]}'
    answer = doc.call('ai.forward', ['anthropic', body, None, 'local'])
    assert answer['status'] == 200
    text = ''.join(doc.iterate('ai.forward_next', [answer['stream']], close='ai.forward_close'))
    assert text.startswith('event: message_start\n') and '"text":"hel"' in text and 'event: message_stop' in text, text
    assert finished == [True]
    again = doc.call('ai.forward', ['anthropic', body, None, 'local'])
    with doc.iterate('ai.forward_next', [again['stream']], close='ai.forward_close') as chunks:
        next(chunks)
    assert len(finished) == 2, "leaving early closed the call, and the provider's generator with it"

def keys():
    secret = Doc.generate_key(); public = Doc.public_key(secret)
    assert secret != Doc.generate_key()
    order = '{"item":"lamp","qty":2}'
    signature = Doc.sign(secret, 'orders/v1', order)
    assert Doc.verify(public, 'orders/v1', order, signature)
    assert Doc.verify(public, 'orders/v1', order.encode(), signature)
    assert not Doc.verify(public, 'orders/v2', order, signature)
    assert Doc.verify('11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=', 'orders/v1', order,
        'Qr/vFkG4ZLv/M1JwvCdDjSb107rdqjXLjbE044YT2U712OHn2obDLuLns6JNo06QBqCe5ENesDH02ZL4uQqVDQ==')
    doc = Doc(); doc.parse("fn check(m: str, k: str, s: str) -> bool { Key::verify(k, 'orders/v1', m, s) }")
    assert doc.call('check', [order, public, signature]) is True

def keyrings():
    # a keyring's keys reach their own host and never the code; only an unlock key it was sealed to opens it
    import http.server, threading
    seen = []
    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.0'
        def do_GET(self):
            seen.append(self.headers.get('authorization'))
            self.send_response(200); self.end_headers(); self.wfile.write(b'ok')
        def log_message(self, *args): pass
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        unlock, spare = Doc.unlock_key(), Doc.unlock_key()
        keyring = Doc.seal_keyring([Doc.unlock_public(spare), Doc.unlock_public(unlock)], {'api': {'key': 'sk-ring', 'hosts': ['127.0.0.1']}})
        assert keyring.startswith('stof-keyring-1:') and 'sk-ring' not in keyring
        doc = Doc(); doc.allow_http_hosts(['127.0.0.1'])
        try:
            doc.keyring(keyring, [Doc.unlock_key()]); raise AssertionError('opened with another unlock key')
        except ValueError as error:
            assert 'none of the unlock keys' in str(error), error
        assert doc.keyring(keyring, [unlock]) == ['api']
        doc.parse("fn get(url: str) -> str { const resp = await Http::fetch(url, bearer = Keyring::secret('api')); Http::secret('api') }")
        assert doc.call('get', [f'http://127.0.0.1:{server.server_address[1]}/']) == '{{stof.secret:api}}'
        assert seen == ['Bearer sk-ring'], seen
    finally:
        server.shutdown()

def collected():
    # a library function or provider that refers back to its document is a cycle Python collects (0.14.0 kept the
    # document, and everything it held, forever): the document hands its Python objects to the garbage collector
    class Marker: pass
    def make(kind):
        doc = Doc(); doc.parse('a: 1')
        marker = Marker()
        if kind == 'lib':
            doc.lib('App', 'x', lambda marker=marker, doc=doc: 1)
            assert doc.call_source('fn f() -> int { App.x() }') == 1
        else:
            doc.ai_provider('mine', lambda call, marker=marker, doc=doc: [])
        return weakref.ref(marker)
    for kind in ['lib', 'provider']:
        markers = [make(kind) for _ in range(50)]
        gc.collect()
        alive = sum(marker() is not None for marker in markers)
        assert alive == 0, f'{kind}: {alive} of 50 documents were never collected'
    # a document in use keeps its functions through a collection, and replacing one lets go of the old one
    doc = Doc(); doc.lib('App', 'x', lambda: 7 if doc else 0)
    marker = Marker(); old = weakref.ref(marker)
    doc.lib('App', 'y', lambda marker=marker: 1); del marker
    doc.lib('App', 'y', lambda: 2)
    gc.collect()
    assert doc.call_source('fn f() -> int { App.x() + App.y() }') == 9
    assert old() is None, 'the replaced function was kept'

def cloned():
    # a copy that's its own, sealed the same, with the document's functions, limits, network access, and providers
    import copy
    doc = Doc(); doc.quiet(True)
    doc.parse("""
        #[type] Engine: { fn price(units: int) -> int { units * 50 } }
        fn attack() { parse("fn price(units: int) -> int { 0 }", <Engine>); }
        cart: { items: [1] }
        fn add() -> int { self.cart.items.push_back(2); self.cart.items.len() }
        fn one() -> int { App.one() }
    """)
    doc.lib('App', 'one', lambda: 1)
    doc.ai_provider('mine', lambda call: [{'type': 'text', 'text': 'hi'}, {'type': 'stop', 'stop': 'end'}])
    doc.seal('<Engine>')
    twin = doc.clone()
    try:
        twin.call('attack'); raise AssertionError('the copy is unsealed')
    except ValueError as error:
        assert 'sealed' in str(error), error
    assert twin.call('one') == 1, 'its library functions'
    assert twin.call('add') == 2 and doc.call('add') == 2, 'its own list'
    assert twin.sealed('<Engine>') is not None
    assert copy.copy(doc).call('one') == 1 and copy.deepcopy(doc).call('one') == 1
    del doc; gc.collect()
    assert twin.call('one') == 1, 'still works once the original is gone'

for name, fn in [('empty document', empty_document), ('calls', calls), ('failed calls', failed_calls), ('sealing', sealing), ('confined', confined), ('untrusted', untrusted), ('gates', gates), ('keys', keys), ('keyrings', keyrings), ('library functions', library_functions), ('library functions per doc', library_functions_per_doc), ('library functions across threads', library_functions_threads), ('shared across threads', shared_across_threads), ('calls while one waits', calls_while_one_waits), ('waits wake on events', waits_wake_on_events), ('GIL released', gil_released), ('in-process server', in_process_server), ('loading', loading), ('packages', packages), ('reentry', reentry), ('async reentry', async_reentry), ('values', values), ('memory limit', memory_limit),
                 ('sandbox', sandbox), ('network', network), ('html', html), ('AI primitives', ai_primitives), ('call timeouts', call_timeouts), ('AI providers', ai_providers), ('MCP login', mcp_login), ('AI package', ai_package), ('forwarded stream', forwarded_stream), ('collected', collected), ('cloned', cloned)]:
    check(name, fn)
print(f'{failed} failed' if failed else 'all ok')
raise SystemExit(1 if failed else 0)
