use std::time::Duration;

const MODELS_URL: &str = "https://neuro.tfcp.ru/v1/models";

#[derive(Debug, PartialEq, Eq)]
pub enum GatewayError {
    InvalidKey,
    Forbidden,
    Unavailable,
    InvalidResponse,
}

pub fn fetch_models(key: &str) -> Result<Vec<String>, GatewayError> {
    fetch_models_at(key, MODELS_URL)
}

fn fetch_models_at(key: &str, url: &str) -> Result<Vec<String>, GatewayError> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| GatewayError::Unavailable)?;
    let response = client
        .get(url)
        .header("x-bf-vk", key)
        .send()
        .map_err(|_| GatewayError::Unavailable)?;
    match response.status().as_u16() {
        401 => return Err(GatewayError::InvalidKey),
        403 => return Err(GatewayError::Forbidden),
        200..=299 => (),
        _ => return Err(GatewayError::Unavailable),
    }
    let body: serde_json::Value = response.json().map_err(|_| GatewayError::InvalidResponse)?;
    let models = body
        .get("data")
        .and_then(serde_json::Value::as_array)
        .ok_or(GatewayError::InvalidResponse)?;
    Ok(models
        .iter()
        .filter_map(|model| model.get("id").and_then(serde_json::Value::as_str))
        .map(str::to_owned)
        .collect())
}

impl GatewayError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::InvalidKey => {
                "API-ключ отклонён. Проверьте ключ или обратитесь к тому, кто его выдал."
            }
            Self::Forbidden => "Доступ к YarpNeuro запрещён. Обратитесь к администратору сервиса.",
            Self::Unavailable => {
                "Не удалось связаться с YarpNeuro. Проверьте интернет и повторите попытку."
            }
            Self::InvalidResponse => {
                "YarpNeuro вернул ответ неизвестного формата. Повторите попытку или обратитесь к администратору."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    fn server(status: &str, body: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request).unwrap();
            stream.write_all(response.as_bytes()).unwrap();
        });
        format!("http://{address}/v1/models")
    }

    #[test]
    fn invalid_key_is_distinguished_from_service_failure() {
        let url = server("401 Unauthorized", "{}");
        assert_eq!(
            fetch_models_at("example", &url),
            Err(GatewayError::InvalidKey)
        );
    }

    #[test]
    fn empty_catalog_does_not_mean_invalid_key() {
        let url = server("200 OK", r#"{"data":[]}"#);
        assert_eq!(fetch_models_at("example", &url), Ok(Vec::new()));
    }

    #[test]
    fn server_failure_is_not_reported_as_an_invalid_key() {
        let url = server("503 Service Unavailable", "{}");
        assert_eq!(
            fetch_models_at("example", &url),
            Err(GatewayError::Unavailable)
        );
    }
}
