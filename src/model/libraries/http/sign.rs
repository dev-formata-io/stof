//
// Copyright 2026 Formata, Inc. All rights reserved.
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

//! Signing requests (Http's `sign`): AWS Signature Version 4. The key is the host's (`Http::secret`), filled in when
//! the request is sent, so a document signs with it without ever reading it. Native and JavaScript hosts sign with
//! this same code.

use sha2::{Digest, Sha256};
use crate::model::seal::{hex, hmac_sha256};


/// How to sign a request with AWS Signature Version 4: the key (`access key id:secret access key`, and
/// `:session token` for temporary credentials), the region, and the service (Ex. 'bedrock').
pub struct AwsSign<'a> {
    pub key: &'a str,
    pub region: &'a str,
    pub service: &'a str,
}

/// The headers that sign a request (to add to it): `x-amz-date`, `x-amz-security-token` (temporary credentials),
/// and `authorization`. `url` is the URL as sent (its query included), and `amz_date` the time, Ex. 20150830T123600Z.
pub fn aws_sigv4(method: &str, url: &str, body: &[u8], sign: &AwsSign, amz_date: &str) -> Result<Vec<(String, String)>, String> {
    let mut parts = sign.key.splitn(3, ':');
    let (Some(access), Some(secret)) = (parts.next(), parts.next()) else {
        return Err("an AWS key is 'access key id:secret access key' (and ':session token' for temporary credentials)".into());
    };
    let token = parts.next().filter(|token| !token.is_empty());
    if amz_date.len() != 16 { return Err(format!("'{amz_date}' isn't an AWS date (Ex. 20150830T123600Z)")); }
    let date = &amz_date[..8];
    let (host, path, query) = split_url(url)?;

    // canonical request: the path encoded again (every service but S3), the query sorted, the signed headers
    let path = if path.is_empty() { "/".to_string() } else { encode(&path, false) };
    let mut pairs: Vec<(String, String)> = query.split('&').filter(|pair| !pair.is_empty()).map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (encode(&decode(key), true), encode(&decode(value), true))
    }).collect();
    pairs.sort();
    let query = pairs.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join("&");
    let mut signed = vec![("host", host.to_string()), ("x-amz-date", amz_date.to_string())];
    if let Some(token) = token { signed.push(("x-amz-security-token", token.to_string())); }
    let headers = signed.iter().map(|(name, value)| format!("{name}:{}\n", value.trim())).collect::<String>();
    let names = signed.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";");
    let request = format!("{}\n{path}\n{query}\n{headers}\n{names}\n{}", method.to_uppercase(), hex(&Sha256::digest(body)));

    let scope = format!("{date}/{}/{}/aws4_request", sign.region, sign.service);
    let to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex(&Sha256::digest(request.as_bytes())));
    let mut key = hmac_sha256(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    for part in [sign.region, sign.service, "aws4_request"] { key = hmac_sha256(&key, part.as_bytes()); }
    let signature = hex(&hmac_sha256(&key, to_sign.as_bytes()));

    let mut out = vec![("x-amz-date".to_string(), amz_date.to_string())];
    if let Some(token) = token { out.push(("x-amz-security-token".to_string(), token.to_string())); }
    out.push(("authorization".to_string(), format!("AWS4-HMAC-SHA256 Credential={access}/{scope}, SignedHeaders={names}, Signature={signature}")));
    Ok(out)
}

/// A URL's host (with its port, when it has one), path, and query, as written.
fn split_url(url: &str) -> Result<(&str, String, &str), String> {
    let rest = url.split_once("://").map(|(_, rest)| rest).ok_or_else(|| format!("'{url}' isn't a URL"))?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, rest) = match rest.find(['/', '?']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    Ok((host, path.to_string(), query))
}

/// Percent-encode as SigV4 does (RFC 3986: letters, digits, '-', '_', '.', '~' as they are), keeping '/' in a path.
fn encode(text: &str, slash: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') || (byte == b'/' && !slash) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Percent-decode a query part ('+' is a space).
fn decode(text: &str) -> String {
    urlencoding::decode(&text.replace('+', " ")).map(|text| text.into_owned()).unwrap_or_else(|_| text.to_string())
}


#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AKIDEXAMPLE:wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY";

    #[test]
    /// AWS's own Signature Version 4 test suite: get-vanilla and get-vanilla-query-order-key-case.
    fn aws_test_suite() {
        let sign = AwsSign { key: KEY, region: "us-east-1", service: "service" };
        let headers = aws_sigv4("GET", "https://example.amazonaws.com/", b"", &sign, "20150830T123600Z").unwrap();
        assert_eq!(headers[1].1, "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31");
        let headers = aws_sigv4("GET", "https://example.amazonaws.com/?Param2=value2&Param1=value1", b"", &sign, "20150830T123600Z").unwrap();
        assert_eq!(headers[1].1, "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500");
    }

    #[test]
    fn session_tokens_and_bad_keys() {
        let sign = AwsSign { key: "AKID:secret:token123", region: "us-west-2", service: "bedrock" };
        let headers = aws_sigv4("POST", "https://bedrock-runtime.us-west-2.amazonaws.com/model/anthropic.claude%3A0/converse", b"{}", &sign, "20261206T120000Z").unwrap();
        assert_eq!(headers[1], ("x-amz-security-token".to_string(), "token123".to_string()));
        // what botocore (the AWS SDK for Python) signs for the same request and time
        assert_eq!(headers[2].1, "AWS4-HMAC-SHA256 Credential=AKID/20261206/us-west-2/bedrock/aws4_request, SignedHeaders=host;x-amz-date;x-amz-security-token, Signature=444ae4e8b896299c312326c2d83600b3b59c10d814edcf5efeb54321bef3d448");
        assert!(aws_sigv4("GET", "https://example.com/", b"", &AwsSign { key: "no-colon", region: "r", service: "s" }, "20261206T120000Z").is_err());
        assert_eq!(encode("/model/anthropic.claude%3A0/converse", false), "/model/anthropic.claude%253A0/converse", "the path is encoded again");
    }
}
