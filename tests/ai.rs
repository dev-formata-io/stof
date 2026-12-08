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


#[cfg(feature = "ai")]
/// The package built into the crate (official/ai/ai.bstf, the "ai" feature): `import '@formata/ai'` and
/// Graph::load_ai without a file.
mod built_in {
    use stof::{model::{Graph, Profile}, runtime::{Runtime, Val}};

    const CHAT: &str = r#"
        Ai ai: {}
        #[init] fn mock() { self.ai.provider('test', {'adapter': 'mock', 'script': [{'text': 'built in'}]}); }
        fn ask() -> str { const response = await self.ai.chat({'model': 'test/m', 'messages': []}); response.get('text') }
    "#;

    #[test]
    fn import_without_a_file() {
        let mut graph = Graph::default();
        graph.parse_stof_src(&format!("import '@formata/ai';\n{CHAT}"), None, Profile::prod()).unwrap();
        assert_eq!(Runtime::call(&mut graph, "ask", vec![]).unwrap(), Val::from("built in"));
        assert!(graph.find_node_named("root.AiAdapters", None).is_some(), "into the importing object, like a .pkg");

        // a document has it once: another import is skipped (its types are the document's)
        graph.parse_stof_src("import '@formata/ai' as self.again;", None, Profile::prod()).unwrap();
        assert_eq!(graph.typemap.get("Ai").map(|types| types.len()), Some(1));
        graph.load_ai().unwrap();
        assert!(graph.find_root_named("AiPackage").is_none(), "load_ai does nothing either");
    }

    /// The names of a document's fields and functions, sorted.
    fn names(graph: &Graph) -> Vec<String> {
        let mut names: Vec<String> = graph.data.values().map(|data| data.name.as_ref().to_string()).collect();
        names.sort();
        names
    }

    #[test]
    /// official/ai/ai.bstf is the package as it is now: every field and function, by name. When this fails, the
    /// package changed without generating it again: `stof run project.stof -a ai`.
    fn built_in_is_current() {
        let mut source = Graph::default();
        source.allow_system();
        source.quiet(true);
        source.parse_stof_src("import pkg './official/ai';", None, Profile::prod()).unwrap();
        let mut built_in = Graph::default();
        built_in.parse_stof_src("import '@formata/ai';", None, Profile::prod()).unwrap();
        let (source, built_in) = (names(&source), names(&built_in));
        let missing: Vec<&String> = source.iter().filter(|name| !built_in.contains(name)).collect();
        let extra: Vec<&String> = built_in.iter().filter(|name| !source.contains(name)).collect();
        assert!(source == built_in, "official/ai/ai.bstf is older than the package (run `stof run project.stof -a ai`): missing {missing:?}, extra {extra:?}");
    }

    #[test]
    fn load_ai() {
        let mut graph = Graph::default();
        graph.load_ai().unwrap();
        assert!(graph.find_node_named("AiPackage.AiAdapters", None).is_some(), "the root object AiPackage");
        graph.parse_stof_src(CHAT, None, Profile::prod()).unwrap();
        assert_eq!(Runtime::call(&mut graph, "ask", vec![]).unwrap(), Val::from("built in"));
        graph.load_ai().unwrap();
        assert_eq!(graph.typemap.get("Ai").map(|types| types.len()), Some(1), "once");
        assert!(graph.find_node_named("AiPackage.TestAiValues", None).is_none() && graph.find_node_named("TestAiValues", None).is_none(), "without its tests");
    }
}


#[cfg(feature = "http")]
/// Calls over HTTP to a local server that plays recorded Chat Completions responses (official/ai/tests/fixtures),
/// sent in small pieces so the stream is split anywhere, as a real one is.
mod over_http {
    use std::{collections::HashMap, io::{BufRead, BufReader, Read, Write}, net::TcpListener, sync::{Arc, Mutex}, time::Duration};
    use stof::{model::{Graph, Profile}, runtime::{Runtime, Val}};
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
            let content_type = if name.ends_with(".sse") { "text/event-stream" } else if name.ends_with(".eventstream") { "application/vnd.amazon.eventstream" } else { "application/json" };
            let body = std::fs::read(format!("official/ai/tests/fixtures/{name}")).expect("a fixture");
            Self { status, content_type, body, headers: "" }
        }

        /// A reply with a body written here.
        fn text(status: u16, content_type: &'static str, body: &str) -> Self {
            Self { status, content_type, body: body.as_bytes().to_vec(), headers: "" }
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
        graph.http_secret("mcp", "mcp-token-7d1", ["127.0.0.1"]);
        graph.http_secret("aws", "AKID:secret-key", ["127.0.0.1"]);
        graph.http_secret("bedrock", "brk-123", ["127.0.0.1"]);
        graph.http_secret("google", "goog-key-5", ["127.0.0.1"]);
        graph.http_secret("gcp", "ya29.token", ["127.0.0.1"]);
        graph.http_secret("azure", "az-key-7", ["127.0.0.1"]);
        graph.parse_stof_src(&format!(r#"
            Ai ai: {{}}
            McpServer orders: {{ url: 'http://{address}/mcp', key: 'mcp' }}
            #[init] fn providers() {{
                self.ai.provider('openai', {{'url': 'http://{address}/v1', 'key': 'openai'}});
                self.ai.provider('anthropic', {{'adapter': 'anthropic', 'url': 'http://{address}', 'key': 'anthropic', 'count': 'api'}}); // counts with the endpoint (the default counts locally)
                self.ai.provider('oai', {{'adapter': 'openai', 'url': 'http://{address}/v1', 'key': 'openai'}});
                self.ai.provider('bedrock', {{'adapter': 'bedrock', 'url': 'http://{address}', 'key': 'aws', 'region': 'us-west-2'}});
                self.ai.provider('bedrock_key', {{'adapter': 'bedrock', 'url': 'http://{address}', 'key': 'bedrock', 'auth': 'bearer'}});
                self.ai.provider('google', {{'adapter': 'gemini', 'url': 'http://{address}/v1beta', 'key': 'google'}});
                self.ai.provider('vertex', {{'adapter': 'vertex', 'url': 'http://{address}/v1/projects/acme/locations/global/publishers/anthropic', 'key': 'gcp'}});
                self.ai.provider('azure', {{'adapter': 'azure', 'url': 'http://{address}/openai/v1', 'key': 'azure'}});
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
                assert(pieces.join('').ends_with(run.text), 'streamed (there are event hooks), every turn');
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

            fn said(model: str, streamed: bool) -> str {{
                using request = new {{ model, retries: 0, messages: [new {{ role: 'user', content: 'Where is my refund?' }}], meta: {{'pieces': []}} }};
                const response = await self.ai.chat(request, streamed ? self.watcher : null);
                `${{response.text}}|${{response.stop}}|${{response.usage.get('input')}}|${{response.tool_calls.len()}}`
            }}

            fn converse(model: str, streamed: bool) -> str {{
                using request = new {{ model, retries: 0, messages: [new {{ role: 'user', content: 'Order 1042?' }}], meta: {{'pieces': []}} }};
                try {{
                    const response = await self.ai.chat(request, streamed ? self.watcher : null);
                    `${{response.text}}|${{response.stop}}|${{response.tool_calls[0].name}}|${{response.tool_calls[0].args.get('id')}}|${{response.usage.get('input')}}`
                }} catch (error) {{
                    error.get('kind')
                }}
            }}

            capped: {{
                #[ai-before] fn cap(ctx: obj) {{ ctx.request.max_tokens = 10; }}
            }}

            fn forwarded(body: str, capped: bool) -> str {{
                const answer = await self.ai.forward('anthropic', body, capped ? self.capped : null);
                if (answer.get('stream') == null) return answer.get('body');
                let text = '';
                let chunk = await self.ai.forward_next(answer.get('stream'));
                while (chunk != null) {{
                    text += chunk;
                    chunk = await self.ai.forward_next(answer.get('stream'));
                }}
                text
            }}

            fn mcp_agent(model: str) -> str {{
                const tools = await self.orders.tools();
                using request = new {{ model, messages: [new {{ role: 'user', content: 'Where is my refund?' }}], tools, meta: {{'pieces': []}} }};
                const run = await self.ai.agent(request, self.watcher); // streamed (there's an event hook)
                assert_eq([run.stop, run.turns, run.text], ['end', 2, 'Your refund for order 1042 is on its way.']);
                assert_eq(self.orders.era, 'modern');
                run.messages[2].content[0].content
            }}

            fn mcp_names() -> str {{
                let names = [];
                try {{
                    for (const tool in await self.orders.tools()) names.push_back(tool.get('name'));
                }} catch (error: map) {{
                    return `${{error.get('kind')}}:${{error.get('challenge')?.get('resource_metadata')}}`;
                }}
                `${{self.orders.era}}:${{self.orders.session}}:${{names.join(',')}}`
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
    const RESPONSES: &str = "oai/gpt-5.4";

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
    /// Bedrock's Converse API: requests signed with AWS Signature Version 4 (the host's key, which the document never
    /// reads), whole answers, streamed answers as AWS event stream messages, and a stream's exception.
    fn bedrock_signed_and_streamed() {
        let (address, requests) = serve(vec![Reply::fixture(200, "bedrock/tools.json"), Reply::fixture(200, "bedrock/tools.eventstream"), Reply::fixture(200, "bedrock/throttled.eventstream")]);
        let mut graph = document(&address);
        let model = Val::from("bedrock/anthropic.claude-v1:0");
        assert_eq!(Runtime::call(&mut graph, "converse", vec![model.clone(), Val::from(false)]).unwrap(), Val::from("Looking it up.|tool_use|lookup_order|1042|388"));
        assert_eq!(Runtime::call(&mut graph, "converse", vec![model.clone(), Val::from(true)]).unwrap(), Val::from("Your refund for order 1042 is on its way.|tool_use|lookup_order|1042|120"));
        assert_eq!(Runtime::call(&mut graph, "converse", vec![model, Val::from(true)]).unwrap(), Val::from("rate_limit"));

        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests[0].path, "/model/anthropic.claude-v1%3A0/converse");
        assert_eq!(requests[1].path, "/model/anthropic.claude-v1%3A0/converse-stream");
        assert!(requests[0].body.contains(r#""messages":[{"content":[{"text":"Order 1042?"}],"role":"user"}]"#), "{}", requests[0].body);
        for request in &requests {
            // the signature a server would check: the same request, signed again here
            let date = request.headers.get("x-amz-date").expect("signed");
            let sign = stof::model::http::sign::AwsSign { key: "AKID:secret-key", region: "us-west-2", service: "bedrock" };
            let expected = stof::model::http::sign::aws_sigv4("POST", &format!("http://{address}{}", request.path), request.body.as_bytes(), &sign, date).unwrap();
            assert_eq!(request.headers.get("authorization"), Some(&expected.last().unwrap().1));
            assert!(!request.body.contains("secret-key") && !request.headers.values().any(|value| value.contains("secret-key")), "the key itself never goes");
        }
    }

    #[test]
    /// A Bedrock API key goes as a bearer token, not signed.
    fn bedrock_api_keys() {
        let (address, requests) = serve(vec![Reply::fixture(200, "bedrock/tools.json")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "converse", vec![Val::from("bedrock_key/amazon.nova-pro-v1:0"), Val::from(false)]).unwrap(), Val::from("Looking it up.|tool_use|lookup_order|1042|388"));
        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests[0].headers.get("authorization").map(String::as_str), Some("Bearer brk-123"));
        assert!(requests[0].headers.get("x-amz-date").is_none());
    }

    #[test]
    /// Gemini on AI Studio (its key header), whole and streamed, and the thought signature on a function call.
    fn gemini_whole_and_streamed() {
        let (address, requests) = serve(vec![Reply::fixture(200, "gemini/tools.json"), Reply::fixture(200, "gemini/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "said", vec![Val::from("google/gemini-2.5-flash"), Val::from(false)]).unwrap(), Val::from("Looking it up.|tool_use|320|1"));
        assert_eq!(Runtime::call(&mut graph, "said", vec![Val::from("google/gemini-2.5-flash"), Val::from(true)]).unwrap(), Val::from("Your refund for order 1042 is on its way.|end|156|0"));
        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests[0].path, "/v1beta/models/gemini-2.5-flash:generateContent");
        assert_eq!(requests[1].path, "/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse");
        assert_eq!(requests[0].headers.get("x-goog-api-key").map(String::as_str), Some("goog-key-5"));
        assert!(requests[0].headers.get("authorization").is_none());
    }

    #[test]
    /// Claude on Vertex AI: the Messages API at the project's rawPredict, with a bearer token and Vertex's version.
    fn vertex_claude() {
        let (address, requests) = serve(vec![Reply::fixture(200, "anthropic/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "said", vec![Val::from("vertex/claude-sonnet-5-5"), Val::from(true)]).unwrap(), Val::from("Your refund for order 1042 is on its way.|end|156|0"));
        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests[0].path, "/v1/projects/acme/locations/global/publishers/anthropic/models/claude-sonnet-5-5:streamRawPredict");
        assert_eq!(requests[0].headers.get("authorization").map(String::as_str), Some("Bearer ya29.token"));
        assert!(requests[0].headers.get("x-api-key").is_none() && requests[0].headers.get("anthropic-version").is_none());
        assert!(requests[0].body.contains(r#""anthropic_version":"vertex-2023-10-16""#) && !requests[0].body.contains(r#""model""#), "{}", requests[0].body);
    }

    #[test]
    /// Azure OpenAI: Chat Completions at the resource's v1 API, with the key as api-key.
    fn azure_openai() {
        let (address, requests) = serve(vec![Reply::fixture(200, "openai_chat/text.sse")]);
        let mut graph = document(&address);
        let said = Runtime::call(&mut graph, "said", vec![Val::from("azure/gpt-4o-prod"), Val::from(true)]).unwrap();
        assert!(matches!(&said, Val::Str(text) if text.starts_with("Your refund")), "{said:?}");
        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests[0].path, "/openai/v1/chat/completions");
        assert_eq!(requests[0].headers.get("api-key").map(String::as_str), Some("az-key-7"));
        assert!(requests[0].headers.get("authorization").is_none());
        assert!(requests[0].body.contains(r#""model":"gpt-4o-prod""#), "{}", requests[0].body);
    }

    const FORWARDED: &str = r#"{"model":"claude-sonnet-5-5","max_tokens":1024,"messages":[{"role":"user","content":"Order 1042?"}],"x_new_field":{"a":1}}"#;

    #[test]
    /// A forwarded request the hooks didn't change goes out as it came (with the model), and the provider's answer
    /// comes back as it is: what the app's SDK would have sent and received, fields no adapter knows included.
    fn forward_passes_through() {
        let (address, requests) = serve(vec![Reply::fixture(200, "anthropic/tools.json"), Reply::fixture(200, "anthropic/text.sse")]);
        let mut graph = document(&address);
        let answer = Runtime::call(&mut graph, "forwarded", vec![Val::from(FORWARDED), Val::from(false)]).unwrap();
        assert_eq!(answer, Val::from(std::fs::read_to_string("official/ai/tests/fixtures/anthropic/tools.json").unwrap().as_str()), "the provider's own bytes");
        let streamed = FORWARDED.replace(r#""max_tokens":1024,"#, r#""max_tokens":1024,"stream":true,"#);
        let answer = Runtime::call(&mut graph, "forwarded", vec![Val::from(streamed.as_str()), Val::from(false)]).unwrap();
        let Val::Str(text) = answer else { panic!("text") };
        assert!(text.contains("event: ping\n"), "every event the provider sent, as it sent it: {text}");
        let requests = requests.lock().unwrap().clone();
        assert!(requests[0].body.contains(r#""content":"Order 1042?""#) && requests[0].body.contains(r#""x_new_field":{"a":1}"#), "{}", requests[0].body);
        assert!(requests[1].body.contains(r#""stream":true"#), "{}", requests[1].body);
    }

    #[test]
    /// A host forwards a streamed request one call at a time (`ai.forward`, then `ai.forward_next` until null), as a
    /// router writes the answer to its response: a call that returns leaves its streams open for the next. A call
    /// that fails closes the streams it opened.
    fn forward_streams_across_host_calls() {
        let (address, _) = serve(vec![Reply::fixture(200, "anthropic/text.sse"), Reply::fixture(200, "anthropic/text.sse")]);
        let mut graph = document(&address);
        let streamed = FORWARDED.replace(r#""max_tokens":1024,"#, r#""max_tokens":1024,"stream":true,"#);
        let answer = Runtime::call(&mut graph, "ai.forward", vec![Val::from("anthropic"), Val::from(streamed.as_str()), Val::Null, Val::from("anthropic")]).unwrap();
        let Val::Map(answer) = answer else { panic!("a map") };
        let stream = answer.iter().find(|(key, _)| key.read().to_string() == "stream").map(|(_, val)| val.read().clone()).expect("a stream");
        let mut text = String::new();
        loop {
            match Runtime::call(&mut graph, "ai.forward_next", vec![stream.clone()]).unwrap() {
                Val::Null => break,
                Val::Str(chunk) => text.push_str(&chunk),
                other => panic!("{other:?}"),
            }
        }
        assert!(text.starts_with("event: message_start\n") && text.contains("event: message_stop\n"), "{text}");

        graph.parse_stof_src(&format!(r#"
            kept: null
            async fn opens() {{ self.kept = await Http::stream('http://{address}/v1/messages'); }}
            async fn opens_then_fails() {{ self.kept = await Http::stream('http://{address}/v1/messages'); throw('failed'); }}
            async fn read_kept() -> unknown {{ await Http::next(self.kept) }}
        "#), None, Profile::default()).unwrap();
        Runtime::call(&mut graph, "opens", vec![]).unwrap();
        assert!(matches!(Runtime::call(&mut graph, "read_kept", vec![]).unwrap(), Val::Blob(_)), "still open in the next call");
        assert!(Runtime::call(&mut graph, "opens_then_fails", vec![]).is_err());
        assert_eq!(Runtime::call(&mut graph, "read_kept", vec![]).unwrap(), Val::Null, "closed with the call that failed");
    }

    #[test]
    /// A client that stops reading a forwarded stream at the last frame it knows (OpenAI's Python SDK stops at [DONE])
    /// has a call that's done: the events that came with those frames (the usage, the stop) are taken before they're
    /// handed over, so the after hooks run. One that stops earlier cancels the call.
    fn forward_finishes_with_the_last_frame() {
        let (address, _) = serve(vec![Reply::fixture(200, "openai_chat/text.sse"), Reply::fixture(200, "openai_chat/text.sse")]);
        let mut graph = document(&address);
        graph.parse_stof_src(r#"
            endings: {
                log: []
                #[ai-after] fn after(ctx: obj) { self.log.push_back('after'); }
                #[ai-error] fn failed(ctx: obj) { self.log.push_back(ctx.error.get('kind')); }
            }
            async fn stops_at(last: str) -> list {
                const body = {'model': 'gpt-4o', 'stream': true, 'messages': [{'role': 'user', 'content': 'Hi'}]};
                const answer = await self.ai.forward('openai_chat', body, self.endings, 'openai');
                let text = await self.ai.forward_next(answer.get('stream'));
                while (!text.contains(last)) text = await self.ai.forward_next(answer.get('stream'));
                await self.ai.forward_close(answer.get('stream'));
                self.endings.log
            }
        "#, None, Profile::default()).unwrap();
        Runtime::call(&mut graph, "stops_at", vec![Val::from("[DONE]")]).unwrap();
        let log = Runtime::call(&mut graph, "stops_at", vec![Val::from("data: {")]).unwrap();
        let Val::List(log) = log else { panic!("a list") };
        let log: Vec<String> = log.iter().map(|val| val.read().to_string()).collect();
        assert_eq!(log, vec!["after".to_string(), "cancelled".to_string()]);
    }

    #[test]
    /// A forwarded request a hook changed is sent as the adapter writes it, and answered in the format it came in.
    fn forward_translates_what_hooks_change() {
        let (address, requests) = serve(vec![Reply::fixture(200, "anthropic/tools.json")]);
        let mut graph = document(&address);
        let answer = Runtime::call(&mut graph, "forwarded", vec![Val::from(FORWARDED), Val::from(true)]).unwrap();
        let fixture = std::fs::read_to_string("official/ai/tests/fixtures/anthropic/tools.json").unwrap();
        assert_ne!(answer, Val::from(fixture.as_str()), "written by the adapter, not passed through");
        let Val::Str(text) = answer else { panic!("text") };
        assert!(text.contains(r#""type":"message""#) && text.contains(r#""stop_reason":"tool_use""#), "{text}");
        let requests = requests.lock().unwrap().clone();
        assert!(requests[0].body.contains(r#""max_tokens":10"#), "the hook's change: {}", requests[0].body);
        assert!(requests[0].body.contains(r#""x_new_field":{"a":1}"#), "unmapped fields still go: {}", requests[0].body);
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

    /// A modern MCP server's discover result, as JSON for the request with this id.
    fn discovered(id: u64) -> String {
        format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{{"tools":{{}}}}}}}}"#)
    }

    /// The orders server's tools: lookup_order, whose id goes in a header too.
    fn order_tools(id: u64) -> String {
        format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{"tools":[{{"name":"lookup_order","description":"Look up an order","inputSchema":{{"type":"object","properties":{{"id":{{"type":"integer","x-mcp-header":"Order"}}}},"required":["id"]}}}}]}}}}"#)
    }

    #[test]
    fn an_mcp_servers_tools_in_an_agent() {
        let (address, requests) = serve(vec![
            Reply::text(200, "application/json", &discovered(1)),
            Reply::text(200, "application/json", &order_tools(2)),
            Reply::fixture(200, "openai_chat/tools.sse"),
            // the tool call's answer streamed: a keep-alive comment and a progress notification, then the response
            Reply::text(200, "text/event-stream", concat!(
                ": keep-alive\n\n",
                "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"progressToken\":\"p1\",\"progress\":1,\"total\":2}}\n\n",
                "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"order 1042: refunded\"}],\"isError\":false}}\n\n",
            )),
            Reply::fixture(200, "openai_chat/text.sse"),
        ]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "mcp_agent", vec![Val::from(OPENAI)]).unwrap(), Val::from("order 1042: refunded"));
        let requests = requests.lock().unwrap().clone();
        let paths: Vec<&str> = requests.iter().map(|request| request.path.as_str()).collect();
        assert_eq!(paths, ["/mcp", "/mcp", "/v1/chat/completions", "/mcp", "/v1/chat/completions"]);

        let discover = &requests[0];
        assert_eq!(discover.headers.get("authorization").map(String::as_str), Some("Bearer mcp-token-7d1"), "the key, put in by the host");
        assert_eq!(discover.headers.get("mcp-protocol-version").map(String::as_str), Some("2026-07-28"));
        assert_eq!(discover.headers.get("mcp-method").map(String::as_str), Some("server/discover"));
        assert_eq!(discover.headers.get("accept").map(String::as_str), Some("application/json, text/event-stream"));
        assert!(discover.body.contains(r#""io.modelcontextprotocol/protocolVersion":"2026-07-28""#), "{}", discover.body);

        let offered = &requests[2].body;
        assert!(offered.contains(r#""name":"lookup_order","parameters":{"properties":{"id":{"type":"integer","x-mcp-header":"Order"}},"required":["id"],"type":"object"}"#), "the server's tool, offered to the model: {offered}");

        let call = &requests[3];
        assert_eq!(call.headers.get("mcp-method").map(String::as_str), Some("tools/call"));
        assert_eq!(call.headers.get("mcp-name").map(String::as_str), Some("lookup_order"));
        assert_eq!(call.headers.get("mcp-param-order").map(String::as_str), Some("1042"), "the x-mcp-header argument, mirrored");
        assert!(call.body.contains(r#""arguments":{"id":1042}"#), "{}", call.body);

        let second = &requests[4].body;
        assert!(second.contains(r#"{"content":"order 1042: refunded","role":"tool","tool_call_id":"call_8Qm2vL1sXc"}"#), "the result went back: {second}");
    }

    #[test]
    fn a_legacy_mcp_server_over_http() {
        let (address, requests) = serve(vec![
            Reply::text(401, "text/plain", "missing token").with_headers("WWW-Authenticate: Bearer resource_metadata=\"http://127.0.0.1/.well-known/oauth-protected-resource\"\r\n"),
            Reply::text(400, "text/plain", "Bad Request: No valid session ID provided"),
            Reply::text(200, "text/event-stream", "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"orders\",\"version\":\"0.9.0\"}}}\n\n")
                .with_headers("mcp-session-id: s-77\r\n"),
            Reply::text(202, "text/plain", ""),
            Reply::text(200, "application/json", &order_tools(4)),
        ]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "mcp_names", vec![]).unwrap(), Val::from("auth:http://127.0.0.1/.well-known/oauth-protected-resource"), "where to log in, for the host");
        assert_eq!(Runtime::call(&mut graph, "mcp_names", vec![]).unwrap(), Val::from("legacy:s-77:lookup_order"), "after the 401, the next request found the era");
        let requests = requests.lock().unwrap().clone();
        assert!(requests[2].body.contains(r#""method":"initialize""#), "{}", requests[2].body);
        assert!(requests[2].headers.get("mcp-protocol-version").is_none(), "no revision before the handshake");
        assert!(requests[3].body.contains(r#""method":"notifications/initialized""#), "{}", requests[3].body);
        let list = &requests[4];
        assert_eq!(list.headers.get("mcp-session-id").map(String::as_str), Some("s-77"));
        assert_eq!(list.headers.get("mcp-protocol-version").map(String::as_str), Some("2025-11-25"));
        assert!(!list.body.contains("_meta"), "{}", list.body);
    }

    #[test]
    fn responses_streamed_call() {
        let (address, requests) = serve(vec![Reply::fixture(200, "openai/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "streamed", vec![Val::from(RESPONSES)]).unwrap(), Val::from("ok"));
        let request = requests.lock().unwrap()[0].clone();
        assert_eq!(request.path, "/v1/responses");
        assert_eq!(request.headers.get("authorization").map(String::as_str), Some("Bearer sk-test-4c2e"), "the key, put in by the host");
        assert!(request.body.contains(r#""stream":true"#), "{}", request.body);
        assert!(request.body.contains(r#""store":false"#) && request.body.contains(r#""include":["reasoning.encrypted_content"]"#), "{}", request.body);
        assert!(request.body.contains(r#""input":[{"content":"Where is my refund?","role":"user"}]"#), "{}", request.body);
        assert!(!request.body.contains("sk-test"), "the key is only in the header");
    }

    #[test]
    fn responses_whole_call_and_agent() {
        let (address, requests) = serve(vec![Reply::fixture(200, "openai/tools.json"), Reply::fixture(200, "openai/tools.sse"), Reply::fixture(200, "openai/text.sse")]);
        let mut graph = document(&address);
        assert_eq!(Runtime::call(&mut graph, "whole", vec![Val::from(RESPONSES)]).unwrap(), Val::from("ok"));
        assert_eq!(Runtime::call(&mut graph, "agent", vec![Val::from(RESPONSES)]).unwrap(), Val::from("ok"));
        let requests = requests.lock().unwrap().clone();
        let first = &requests[0].body;
        assert!(!first.contains(r#""stream""#), "not streamed: {first}");
        assert!(first.contains(r#""tools":[{"description":"Look up an order","name":"lookup_order","parameters":{"properties":{"id":{"type":"integer"}},"required":["id"],"type":"object"},"type":"function"}]"#), "{first}");
        let second = &requests[2].body;
        assert!(second.contains(r#"{"encrypted_content":"gAAAAABo-enc-1","id":"rs_0a1b2c","summary":[{"text":"**Checking the order**\n\nThe user wants their refund status.","type":"summary_text"}],"type":"reasoning"},{"content":[{"text":"Let me look that up.","type":"output_text"}],"phase":"commentary","role":"assistant","type":"message"},{"arguments":"{\"id\":1042}","call_id":"call_8Qm2vL1sXc","id":"fc_9d8e7f","name":"lookup_order","type":"function_call"},{"call_id":"call_8Qm2vL1sXc","output":"{\"id\":1042,\"status\":\"refunded\"}","type":"function_call_output"}"#), "the reasoning, the commentary, the call, and its result went back, in order: {second}");
    }

    #[test]
    fn responses_errors() {
        let (address, _) = serve(vec![
            Reply::fixture(401, "openai_chat/error_401.json"),
            Reply::fixture(429, "openai_chat/error_429_quota.json"),
            Reply::fixture(200, "openai/stream_error.sse"),
            Reply::fixture(200, "openai/failed.sse"),
            Reply::fixture(200, "openai/incomplete.sse"),
        ]);
        let mut graph = document(&address);
        assert_eq!(error_of(&mut graph, RESPONSES, false), ("auth".into(), false, Val::from(401)));
        assert_eq!(error_of(&mut graph, RESPONSES, true), ("quota".into(), false, Val::from(429)), "streamed: the error body is read too");
        assert_eq!(error_of(&mut graph, RESPONSES, true), ("server".into(), true, Val::Null), "an error event");
        assert_eq!(error_of(&mut graph, RESPONSES, true), ("rate_limit".into(), true, Val::Null), "a failed response");
        assert_eq!(error_of(&mut graph, RESPONSES, true), ("none".into(), false, Val::Null), "cut off at max_output_tokens is a stop, not an error");
    }
}
