//
// Copyright 2025 Formata, Inc. All rights reserved.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//

//! The @formata/ai package (official/ai): its own Stof tests (no network: the mock provider, and adapters fed recorded
//! chunks), and, with the `http` feature, calls over HTTP to a local server playing recorded provider responses.

use stof::model::{Graph, Profile};


/// A document with the package imported (test profile, so its tests come too).
fn package() -> Graph {
    let mut graph = Graph::default();
    graph.allow_system(); // to import the package from its directory
    graph.quiet(true);
    graph.parse_stof_src("import pkg './official/ai';", None, Profile::test()).expect("the package parses");
    graph
}

#[test]
/// The package's #[test] functions (official/ai/tests).
fn package_tests() {
    let mut graph = package();
    match graph.test(None, true) {
        Ok(report) => println!("{report}"),
        Err(error) => panic!("{error}"),
    }
}

#[test]
/// The same tests one at a time, each failing if it leaves objects behind: a call keeps everything it makes under
/// the request it was given, so dropping the request drops it all.
fn package_tests_leave_nothing() {
    let mut graph = package();
    match graph.test_leaks(None, true) {
        Ok(report) => println!("{report}"),
        Err(error) => panic!("{error}"),
    }
}

#[test]
/// The package without its tests (the prod profile): nothing from tests/ comes along.
fn package_in_prod() {
    let mut graph = Graph::default();
    graph.allow_system();
    graph.parse_stof_src("import pkg './official/ai';", None, Profile::prod()).expect("the package parses");
    assert!(graph.find_node_named("root.Ai.adapters.openai_chat", None).is_some());
    assert!(graph.find_node_named("TestAiValues", None).is_none(), "tests aren't part of the package in prod");
}

#[test]
/// official/mod.stof (which the repository's pkg.stof imports for `stof test`) brings in the package and its tests.
fn official_packages() {
    let mut graph = Graph::default();
    graph.allow_system();
    graph.quiet(true);
    graph.parse_stof_src("import './official/mod';", None, Profile::test()).expect("official/mod.stof parses");
    assert!(graph.find_node_named("root.Ai", None).is_some());
    assert!(graph.find_node_named("TestAiValues", None).is_some());
}


#[cfg(feature = "http")]
/// Calls over HTTP to a local server that plays recorded Chat Completions responses (official/ai/tests/fixtures),
/// sent in small pieces so the stream is split anywhere, as a real one is.
mod over_http {
    use std::{collections::HashMap, io::{BufRead, BufReader, Read, Write}, net::TcpListener, sync::{Arc, Mutex}, time::Duration};
    use stof::{model::Graph, runtime::{Runtime, Val}};
    use super::package;

    /// A request the server got.
    #[derive(Debug, Clone)]
    struct Request {
        path: String,
        headers: HashMap<String, String>,
        body: String,
    }

    /// A reply: status, content type, and the body (a fixture file under official/ai/tests/fixtures, or text).
    struct Reply {
        status: u16,
        content_type: &'static str,
        body: Vec<u8>,
        headers: &'static str,
    }
    impl Reply {
        fn fixture(status: u16, name: &str) -> Self {
            let content_type = if name.ends_with(".sse") { "text/event-stream" } else { "application/json" };
            let body = std::fs::read(format!("official/ai/tests/fixtures/{name}")).expect("a fixture");
            Self { status, content_type, body, headers: "" }
        }

        /// The reply with more headers (each line ending in \r\n).
        fn with_headers(mut self, headers: &'static str) -> Self {
            self.headers = headers;
            self
        }
    }

    /// A server answering each request with the next reply. Returns its address and the requests it got.
    fn serve(replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<Request>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for (stream, reply) in listener.incoming().zip(replies) {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let mut headers = HashMap::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let header = header.trim_end();
                    if header.is_empty() { break; }
                    if let Some((name, value)) = header.split_once(':') {
                        headers.insert(name.trim().to_lowercase(), value.trim().to_string());
                    }
                }
                let length = headers.get("content-length").and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                seen.lock().unwrap().push(Request { path, headers, body: String::from_utf8(body).unwrap() });

                let head = format!("HTTP/1.1 {} X\r\ncontent-type: {}\r\n{}connection: close\r\n\r\n", reply.status, reply.content_type, reply.headers);
                if stream.write_all(head.as_bytes()).is_err() { continue; }
                for piece in reply.body.chunks(97) {
                    if stream.write_all(piece).is_err() { break; }
                    let _ = stream.flush();
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        });
        (address, requests)
    }

    /// The package, allowed to reach the server, with an OpenAI-style provider there that has a key.
    fn document(address: &str) -> Graph {
        let mut graph = package();
        graph.allow_http_hosts([address]);
        graph.http_secret("openai", "sk-test-4c2e", ["127.0.0.1"]);
        graph.http_secret("anthropic", "sk-ant-test-91f0", ["127.0.0.1"]);
        graph.parse_stof_src(&format!(r#"
            Ai ai: {{}}
            #[init] fn providers() {{
                self.ai.provider('openai', {{'url': 'http://{address}/v1', 'key': 'openai'}});
                self.ai.provider('anthropic', {{'adapter': 'anthropic', 'url': 'http://{address}', 'key': 'anthropic'}});
            }}

            watcher: {{
                #[ai-event] fn text(ctx: obj, event: map) {{ if (event.get('type') == 'text') ctx.request.meta.get('pieces').push_back(event.get('text')); }}
            }}
            kit: {{
                #[tool({{'description': 'Look up an order'}})]
                async fn lookup_order(id: int) -> map {{ {{'id': id, 'status': 'refunded'}} }}
            }}

            fn streamed(model: str) -> str {{
                const pieces = [];
                using request = new {{ model, messages: [new {{ role: 'user', content: 'Where is my refund?' }}], meta: {{'pieces': pieces}} }};
                const response = await self.ai.chat(request, self.watcher);
                assert_eq(response.text, 'Your refund for order 1042 is on its way.');
                assert_eq(pieces.join(''), response.text);
                assert(pieces.len() > 1, 'it arrived in pieces');
                assert_eq([response.usage.get('input'), response.usage.get('cache_read')], [156, 256]);
                assert_eq(response.stop, 'end');
                'ok'
            }}

            fn whole(model: str) -> str {{
                using request = new {{ model, messages: [new {{ role: 'user', content: 'Order 1042?' }}] }};
                const response = await self.ai.chat(request, self.kit);
                assert_eq(response.stop, 'tool_use');
                assert_eq(response.tool_calls[0].name, 'lookup_order');
                assert_eq(response.tool_calls[0].args, {{'id': 1042}});
                'ok'
            }}

            fn agent(model: str) -> str {{
                const pieces = [];
                using request = new {{ model, messages: [new {{ role: 'user', content: 'Where is my refund?' }}], meta: {{'pieces': pieces}} }};
                const run = await self.ai.agent(request, [self.kit, self.watcher]);
                assert_eq(run.stop, 'end');
                assert_eq(run.turns, 2);
                assert_eq(run.text, 'Your refund for order 1042 is on its way.');
                assert_eq(run.usage.get('input'), 388 + 156);
                assert_eq(run.messages[2].content[0].content, '{{"id":1042,"status":"refunded"}}');
                assert_eq(pieces.join(''), run.text, 'streamed (there are event hooks), every turn');
                'ok'
            }}

            waiter: {{
                #[ai-event] fn retry(ctx: obj, event: map) {{ if (event.get('type') == 'retry') ctx.request.meta.get('waits').push_back(event.get('wait')); }}
            }}

            fn retried(model: str, fallback: str) -> str {{
                const waits = [];
                using request = new {{ model, fallback: [fallback], messages: [new {{ role: 'user', content: 'hi' }}], meta: {{'waits': waits}} }};
                const response = await self.ai.chat(request, self.waiter);
                assert_eq(response.text, 'Your refund for order 1042 is on its way.');
                `${{response.provider}}:${{waits.len()}}:${{waits.len() > 0 && waits[0] == 0ms}}`
            }}

            fn count(model: str) -> int {{
                using request = new {{ model, system: 'Be brief.', messages: [new {{ role: 'user', content: 'hi' }}] }};
                await self.ai.count(request, self.kit)
            }}

            fn failing(model: str, stream: bool) -> map {{
                using request = new {{ model, retries: 0, messages: [new {{ role: 'user', content: 'hi' }}], meta: {{'pieces': []}} }};
                try {{
                    await self.ai.chat(request, stream ? self.watcher : null);
                }} catch (error: map) {{
                    return error;
                }}
                {{'kind': 'none'}}
            }}
        "#), None, Default::default()).unwrap();
        graph
    }

    const OPENAI: &str = "openai/gpt-4o";
    const ANTHROPIC: &str = "anthropic/claude-sonnet-5-5";

    fn error_of(graph: &mut Graph, model: &str, stream: bool) -> (String, bool, Val) {
        let error = Runtime::call(graph, "failing", vec![Val::from(model), Val::Bool(stream)]).unwrap();
        let Val::Map(map) = &error else { panic!("{error:?}") };
        let get = |key: &str| map.iter().find(|(k, _)| k.read().to_string() == key).map(|(_, v)| v.read().clone()).unwrap_or(Val::Null);
        (get("kind").to_string(), get("retry").truthy(), get("status"))
    }

    #[test]
    fn a_streamed_call() {
        let (address, requests) = serve(vec![Reply::fixture(200, "openai_chat/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "streamed", vec![Val::from(OPENAI)]).unwrap(), Val::from("ok"));
        let request = requests.lock().unwrap()[0].clone();
        assert_eq!(request.path, "/v1/chat/completions");
        assert_eq!(request.headers.get("authorization").map(String::as_str), Some("Bearer sk-test-4c2e"), "the key, put in by the host");
        assert_eq!(request.headers.get("content-type").map(String::as_str), Some("application/json"));
        assert!(request.body.contains(r#""stream":true"#), "{}", request.body);
        assert!(request.body.contains(r#""stream_options":{"include_usage":true}"#), "{}", request.body);
        assert!(request.body.contains(r#""model":"gpt-4o""#), "{}", request.body);
        assert!(!request.body.contains("sk-test"), "the key is only in the header");
    }

    #[test]
    fn a_whole_call_with_tools() {
        let (address, requests) = serve(vec![Reply::fixture(200, "openai_chat/tools.json")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "whole", vec![Val::from(OPENAI)]).unwrap(), Val::from("ok"));
        let body = requests.lock().unwrap()[0].body.clone();
        assert!(!body.contains(r#""stream""#), "not streamed: {body}");
        assert!(body.contains(r#""tools":[{"function":{"description":"Look up an order","name":"lookup_order","parameters":{"properties":{"id":{"type":"integer"}},"required":["id"],"type":"object"}},"type":"function"}]"#), "{body}");
    }

    #[test]
    fn an_agent_over_http() {
        let (address, requests) = serve(vec![Reply::fixture(200, "openai_chat/tools.sse"), Reply::fixture(200, "openai_chat/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "agent", vec![Val::from(OPENAI)]).unwrap(), Val::from("ok"));
        let second = requests.lock().unwrap()[1].body.clone();
        assert!(second.contains(r#"{"content":null,"role":"assistant","tool_calls":[{"function":{"arguments":"{\"id\":1042}","name":"lookup_order"},"id":"call_8Qm2vL1sXc","type":"function"}]}"#), "the tool call went back: {second}");
        assert!(second.contains(r#"{"content":"{\"id\":1042,\"status\":\"refunded\"}","role":"tool","tool_call_id":"call_8Qm2vL1sXc"}"#), "and its result: {second}");
    }

    #[test]
    fn errors_over_http() {
        let (address, _) = serve(vec![
            Reply::fixture(401, "openai_chat/error_401.json"),
            Reply::fixture(429, "openai_chat/error_429_quota.json"),
            Reply::fixture(401, "openai_chat/error_401.json"),
            Reply::fixture(200, "openai_chat/cut.sse"),
            Reply::fixture(200, "openai_chat/stream_error.sse"),
            Reply { status: 503, content_type: "text/plain", body: b"upstream connect error".to_vec(), headers: "" },
        ]);
        let mut graph = document(&address);
        assert_eq!(error_of(&mut graph, OPENAI, false), ("auth".into(), false, Val::from(401)));
        assert_eq!(error_of(&mut graph, OPENAI, false), ("quota".into(), false, Val::from(429)));
        assert_eq!(error_of(&mut graph, OPENAI, true), ("auth".into(), false, Val::from(401)), "streamed: the error body is read too");
        assert_eq!(error_of(&mut graph, OPENAI, true), ("network".into(), true, Val::Null), "cut off mid-answer");
        assert_eq!(error_of(&mut graph, OPENAI, true), ("server".into(), true, Val::Null), "an error in the stream");
        assert_eq!(error_of(&mut graph, OPENAI, false), ("overloaded".into(), true, Val::from(503)));
    }

    #[test]
    fn a_server_that_isnt_there() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // free once dropped
        let mut graph = document(&format!("127.0.0.1:{port}"));
        assert_eq!(error_of(&mut graph, OPENAI, false), ("network".into(), true, Val::Null));
        assert_eq!(error_of(&mut graph, OPENAI, true), ("network".into(), true, Val::Null));
    }

    #[test]
    fn anthropic_streamed_call() {
        let (address, requests) = serve(vec![Reply::fixture(200, "anthropic/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "streamed", vec![Val::from(ANTHROPIC)]).unwrap(), Val::from("ok"));
        let request = requests.lock().unwrap()[0].clone();
        assert_eq!(request.path, "/v1/messages");
        assert_eq!(request.headers.get("x-api-key").map(String::as_str), Some("sk-ant-test-91f0"), "the key, put in by the host");
        assert_eq!(request.headers.get("anthropic-version").map(String::as_str), Some("2026-10-21"));
        assert!(request.headers.get("authorization").is_none(), "no bearer token");
        assert!(request.body.contains(r#""stream":true"#), "{}", request.body);
        assert!(request.body.contains(r#""max_tokens":4096"#), "{}", request.body);
        assert!(!request.body.contains("sk-ant"), "the key is only in the header");
    }

    #[test]
    fn anthropic_agent_and_count() {
        let (address, requests) = serve(vec![Reply::fixture(200, "anthropic/count.json"), Reply::fixture(200, "anthropic/tools.json"), Reply::fixture(200, "anthropic/tools.sse"), Reply::fixture(200, "anthropic/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "count", vec![Val::from(ANTHROPIC)]).unwrap(), Val::from(1234));
        assert_eq!(Runtime::call(&mut graph, "whole", vec![Val::from(ANTHROPIC)]).unwrap(), Val::from("ok"));
        assert_eq!(Runtime::call(&mut graph, "agent", vec![Val::from(ANTHROPIC)]).unwrap(), Val::from("ok"));
        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests[0].path, "/v1/messages/count_tokens");
        assert_eq!(requests[0].headers.get("x-api-key").map(String::as_str), Some("sk-ant-test-91f0"));
        assert!(requests[0].body.contains(r#""system":"Be brief.""#) && requests[0].body.contains(r#""input_schema""#), "{}", requests[0].body);
        assert!(!requests[0].body.contains("max_tokens"), "the counting endpoint takes no max_tokens: {}", requests[0].body);
        let second = &requests[3].body;
        assert!(second.contains(r#"{"content":[{"id":"toolu_01Qm2vL1sXc8","input":{"id":1042},"name":"lookup_order","type":"tool_use"}],"role":"assistant"}"#), "the tool call went back: {second}");
        assert!(second.contains(r#"{"content":[{"content":"{\"id\":1042,\"status\":\"refunded\"}","tool_use_id":"toolu_01Qm2vL1sXc8","type":"tool_result"}],"role":"user"}"#), "and its result: {second}");
    }

    #[test]
    fn anthropic_errors() {
        let (address, _) = serve(vec![
            Reply::fixture(401, "anthropic/error_401.json"),
            Reply::fixture(429, "anthropic/error_429_spend.json"),
            Reply::fixture(529, "anthropic/error_529.json"),
            Reply::fixture(200, "anthropic/stream_error.sse"),
            Reply::fixture(200, "anthropic/tools.sse"),
        ]);
        let mut graph = document(&address);
        assert_eq!(error_of(&mut graph, ANTHROPIC, false), ("auth".into(), false, Val::from(401)));
        assert_eq!(error_of(&mut graph, ANTHROPIC, true), ("quota".into(), false, Val::from(429)), "a spend cap, streamed: the body is read too");
        assert_eq!(error_of(&mut graph, ANTHROPIC, false), ("overloaded".into(), true, Val::from(529)));
        assert_eq!(error_of(&mut graph, ANTHROPIC, true), ("overloaded".into(), true, Val::Null), "an error event in the stream");
        assert_eq!(error_of(&mut graph, ANTHROPIC, true), ("none".into(), false, Val::Null), "a whole stream is no error");
    }

    #[test]
    fn retries_and_fallback_over_http() {
        let (address, requests) = serve(vec![
            Reply::fixture(529, "anthropic/error_529.json").with_headers("retry-after: 0\r\n"),
            Reply::fixture(200, "anthropic/text.sse"),
            Reply::fixture(401, "openai_chat/error_401.json"),
            Reply::fixture(200, "anthropic/text.sse"),
        ]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "retried", vec![Val::from(ANTHROPIC), Val::from(OPENAI)]).unwrap(), Val::from("anthropic:1:true"), "tried again, after the wait the server asked for");
        assert_eq!(Runtime::call(&mut graph, "retried", vec![Val::from(OPENAI), Val::from(ANTHROPIC)]).unwrap(), Val::from("anthropic:0:false"), "a bad key: on to the fallback at once");
        let paths: Vec<String> = requests.lock().unwrap().iter().map(|request| request.path.clone()).collect();
        assert_eq!(paths, ["/v1/messages", "/v1/messages", "/v1/chat/completions", "/v1/messages"]);
    }
}
