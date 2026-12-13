use std::io::Read;
use std::sync::LazyLock;
use std::time::Duration;

use crate::interp::{RtResult, Vm};
use crate::value::Value;
use super::encoding::url_encode;
use super::util::arg;

const MAX_HTTP_BODY: u64 = 16 << 20;

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build()
});

#[derive(Default, serde::Deserialize)]
struct FileOptions {
    output_filename: Option<std::path::PathBuf>,
    body_filename: Option<std::path::PathBuf>,
    timeout_seconds: Option<u64>,
}

/// Prepared on the VM thread so malformed headers and missing body files are
/// reported before the caller receives a job ID.
pub(super) struct RustgRequest {
    request: ureq::Request,
    body: Vec<u8>,
    output: Option<std::path::PathBuf>,
}

impl RustgRequest {
    pub(super) fn prepare(method: &str, url: &str, body: String, headers: &str, options: &str) -> anyhow::Result<Self> {
        let options: FileOptions = if options.is_empty() { FileOptions::default() } else { serde_json::from_str(options)? };
        let method = match method {
            "post" => "POST", "put" => "PUT", "patch" => "PATCH",
            "delete" => "DELETE", "head" => "HEAD", _ => "GET",
        };
        let mut request = AGENT.request(method, url).set("User-Agent", "dmrun-rustg-subset");
        if !headers.is_empty() {
            for (name, value) in serde_json::from_str::<std::collections::BTreeMap<String, String>>(headers)? {
                request = request.set(&name, &value);
            }
        }
        if let Some(seconds) = options.timeout_seconds {
            request = request.timeout(Duration::from_secs(seconds));
        }
        let body = match options.body_filename {
            Some(path) => std::fs::read(path)?,
            None => body.into_bytes(),
        };
        Ok(Self { request, body, output: options.output_filename })
    }

    pub(super) fn send(self, discard: bool) -> anyhow::Result<String> {
        let response = self.request.send_bytes(&self.body)?;
        if discard { return Ok(String::new()); }
        let status = response.status();
        let mut headers = serde_json::Map::new();
        for name in response.headers_names() {
            if let Some(value) = response.header(&name) {
                headers.insert(name, value.into());
            }
        }
        let body = if let Some(path) = self.output {
            let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            std::io::copy(&mut response.into_reader(), file.as_file_mut())?;
            file.persist(path)?;
            None
        } else {
            Some(response.into_string()?)
        };
        Ok(serde_json::json!({"status_code": status, "headers": headers, "body": body}).to_string())
    }
}

pub(crate) struct HttpRequest {
    url: String,
    method: String,
    form: Vec<(String, String)>,
}

pub(crate) struct HttpResponse {
    status: String,
    headers: Vec<(String, String)>,
    content: Vec<u8>,
}

impl HttpRequest {
    pub fn execute(self) -> Option<HttpResponse> {
        let request = AGENT.request(&self.method, &self.url);
        let response = if self.form.is_empty() {
            request.call()
        } else {
            let body = self.form.into_iter()
                .map(|(k, v)| format!("{}={}", url_encode(&k), url_encode(&v)))
                .collect::<Vec<_>>()
                .join("&");
            request.set("Content-Type", "application/x-www-form-urlencoded").send_string(&body)
        };
        let response = match response {
            Ok(response) => response,
            Err(ureq::Error::Status(_, response)) => response,
            Err(_) => return None,
        };
        let status = format!("{} ({})", response.status(), response.status_text());
        let headers = response.headers_names().into_iter().map(|name| {
            let value = response.header(&name).unwrap_or("").to_string();
            (name, value)
        }).collect();
        let mut content = Vec::new();
        response.into_reader().take(MAX_HTTP_BODY + 1).read_to_end(&mut content).ok()?;
        if content.len() as u64 > MAX_HTTP_BODY {
            return None;
        }
        Some(HttpResponse { status, headers, content })
    }
}

impl Vm {
    pub(crate) fn http_request(&mut self, args: &[Value]) -> RtResult<Option<HttpRequest>> {
        let url = self.flat(&arg(args, 0)).to_string();
        let method = match args.get(4) {
            None | Some(Value::Null) => "GET".to_string(),
            Some(value) => self.flat(value).to_string().to_ascii_uppercase(),
        };
        if method.is_empty() || !method.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Ok(None);
        }
        let mut form = Vec::new();
        if !matches!(args.get(1), None | Some(Value::Null)) {
            let Value::List(list) = arg(args, 1) else {
                self.warn_once("http-export-file", "HTTP world.Export currently accepts an associative list as form data");
                return Ok(None);
            };
            let list = list.borrow();
            for key in &list.items {
                let name = self.flat(key).to_string();
                let value = list.assoc.get(&key.key()).cloned().unwrap_or(Value::Null);
                form.push((name, self.flat(&value).to_string()));
            }
        }
        Ok(Some(HttpRequest { url, method, form }))
    }

    pub(crate) fn http_response_value(&mut self, response: HttpResponse) -> Value {
        let Some(digest) = super::encoding::hash("sha1", &response.content) else { return Value::Null };
        let path = format!("data/dmrun-rsc/http-{digest}.bin");
        if let Some(parent) = std::path::Path::new(&path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if !std::path::Path::new(&path).is_file() && std::fs::write(&path, &response.content).is_err() {
            return Value::Null;
        }
        let list = Value::list(Vec::new());
        if let Value::List(list_ref) = &list {
            let mut list = list_ref.borrow_mut();
            for (key, value) in response.headers {
                let key = Value::str(&key);
                list.items.push(key.clone());
                list.assoc.insert(key.key(), Value::str(&value));
            }
            for (key, value) in [
                ("STATUS", Value::str(&response.status)),
                ("CONTENT", Value::Resource(path.into())),
            ] {
                let key = Value::str(key);
                list.items.push(key.clone());
                list.assoc.insert(key.key(), value);
            }
        }
        list
    }
}
