use crate::{
    analyze, cache,
    engine::Engine,
    render,
    schema::{self, Timeline},
};
use base64::Engine as _;
use serde_json::{json, Value};
use std::{
    io::{BufRead, Cursor, Write},
    path::{Path, PathBuf},
};
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct ParamsError(String);
fn invalid(message: impl Into<String>) -> anyhow::Error {
    ParamsError(message.into()).into()
}
fn required_string<'a>(p: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    p.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("{key} must be a string")))
}
fn integer(p: &Value, key: &str, default: u64) -> anyhow::Result<u64> {
    match p.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| invalid(format!("{key} must be a nonnegative integer"))),
    }
}
fn real(p: &Value, key: &str, default: f64) -> anyhow::Result<f64> {
    match p.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .ok_or_else(|| invalid(format!("{key} must be a number"))),
    }
}
fn flag(p: &Value, key: &str) -> anyhow::Result<bool> {
    match p.get(key) {
        None => Ok(false),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| invalid(format!("{key} must be a boolean"))),
    }
}
fn base(p: &Value) -> anyhow::Result<PathBuf> {
    match p.get("baseDir") {
        Some(v) => Ok(PathBuf::from(
            v.as_str()
                .ok_or_else(|| invalid("baseDir must be a string"))?,
        )),
        None => Ok(std::env::current_dir()?),
    }
}
fn timeline(p: &Value, key: &str) -> anyhow::Result<Timeline> {
    let v = p.get(key).ok_or_else(|| {
        invalid(format!(
            "Missing {key}; supply a file path or timeline object"
        ))
    })?;
    let t = if let Some(path) = v.as_str() {
        Timeline::load(path)?
    } else if v.is_object() {
        schema::from_document(v.clone(), base(p)?)?
    } else {
        return Err(invalid(format!("{key} must be a path or object")));
    };
    t.ensure_valid()?;
    Ok(t)
}
fn image_result(
    img: image::RgbaImage,
    p: &Value,
    now: std::time::Instant,
) -> anyhow::Result<Value> {
    let mut result = json!({"width":img.width(),"height":img.height()});
    if let Some(path) = p.get("outputPath") {
        let path = path
            .as_str()
            .ok_or_else(|| invalid("outputPath must be a string"))?;
        img.save(path)?;
        result["outputPath"] = json!(std::path::absolute(path)?);
    } else {
        let format = match p.get("format") {
            Some(v) => v
                .as_str()
                .ok_or_else(|| invalid("format must be png or rgba"))?,
            None => "png",
        };
        match format {
            "rgba" => {
                result["rgbaBase64"] = json!(base64::prelude::BASE64_STANDARD.encode(img.as_raw()));
            }
            "png" => {
                let mut bytes = Cursor::new(vec![]);
                img.write_to(&mut bytes, image::ImageFormat::Png)?;
                result["pngBase64"] =
                    json!(base64::prelude::BASE64_STANDARD.encode(bytes.into_inner()));
            }
            _ => return Err(invalid("format must be png or rgba")),
        }
    }
    result["renderMs"] = json!(now.elapsed().as_secs_f64() * 1000.0);
    Ok(result)
}
pub fn serve(font: Option<&Path>) -> anyhow::Result<()> {
    serve_with_options(font, None, None)
}
pub fn serve_with_options(
    font: Option<&Path>,
    gpu: Option<&str>,
    encoder: Option<&str>,
) -> anyhow::Result<()> {
    let mut engine = Engine::with_options(font, gpu, encoder)?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let value = match serde_json::from_str::<Value>(&line) {
            Ok(v) => v,
            Err(e) => {
                write_line(
                    &mut output,
                    &error(
                        Value::Null,
                        -32700,
                        "Parse error",
                        Some(json!({"message":e.to_string()})),
                    ),
                )?;
                continue;
            }
        };
        let response = if let Some(batch) = value.as_array() {
            if batch.is_empty() {
                Some(error(Value::Null, -32600, "Invalid Request", None))
            } else {
                let mut responses = vec![];
                for request in batch {
                    if let Some(v) = handle(&mut engine, request, &mut output)? {
                        responses.push(v);
                    }
                }
                if responses.is_empty() {
                    None
                } else {
                    Some(json!(responses))
                }
            }
        } else {
            handle(&mut engine, &value, &mut output)?
        };
        if let Some(response) = response {
            write_line(&mut output, &response)?;
        }
    }
    Ok(())
}
fn write_line(out: &mut impl Write, v: &Value) -> anyhow::Result<()> {
    serde_json::to_writer(&mut *out, v)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}
fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut e = json!({"code":code,"message":message});
    if let Some(data) = data {
        e["data"] = data;
    }
    json!({"jsonrpc":"2.0","id":id,"error":e})
}
fn handle(
    engine: &mut Engine,
    request: &Value,
    out: &mut impl Write,
) -> anyhow::Result<Option<Value>> {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    if !request.is_object()
        || request["jsonrpc"] != "2.0"
        || !request["method"].is_string()
        || request
            .get("id")
            .is_some_and(|v| !v.is_string() && !v.is_number() && !v.is_null())
    {
        return Ok(Some(error(Value::Null, -32600, "Invalid Request", None)));
    }
    let notification = request.get("id").is_none();
    let method = request["method"].as_str().unwrap();
    let p = request.get("params").cloned().unwrap_or(json!({}));
    if !p.is_object() {
        return Ok(if notification {
            None
        } else {
            Some(error(id, -32602, "Named object params required", None))
        });
    }
    let supported = [
        "engine.info",
        "timeline.validate",
        "timeline.diff",
        "frame.render",
        "frame.contact_sheet",
        "media.analyze",
        "render.start",
    ];
    if !supported.contains(&method) {
        return Ok(if notification {
            None
        } else {
            Some(error(id, -32601, "Method not found", None))
        });
    }
    let mut progress_error = None;
    let result = (|| -> anyhow::Result<Value> {
        match method {
            "engine.info" => Ok(engine.info()),
            "timeline.validate" => {
                let v = p
                    .get("timeline")
                    .ok_or_else(|| invalid("Missing timeline"))?;
                if let Some(path) = v.as_str() {
                    schema::validate_file(path)
                } else if v.is_object() {
                    Ok(schema::validation_report(v.clone(), base(&p)?))
                } else {
                    Err(invalid("timeline must be a path or object"))
                }
            }
            "timeline.diff" => {
                let old = timeline(&p, "old")?;
                let new = timeline(&p, "new")?;
                Ok(serde_json::to_value(cache::diff(&old, &new)?)?)
            }
            "frame.render" => {
                let now = std::time::Instant::now();
                let t = timeline(&p, "timeline")?;
                let at = integer(&p, "atMs", 0)?;
                let img = engine.frame(&t, at, real(&p, "scale", 1.0)?, flag(&p, "hud")?)?;
                image_result(img, &p, now)
            }
            "frame.contact_sheet" => {
                let now = std::time::Instant::now();
                let t = timeline(&p, "timeline")?;
                let from = integer(&p, "fromMs", 0)?;
                let to = integer(&p, "toMs", t.duration_ms())?;
                let count = u32::try_from(integer(&p, "count", 8)?)
                    .map_err(|_| invalid("count exceeds u32"))?;
                let cols = u32::try_from(integer(&p, "cols", 4)?)
                    .map_err(|_| invalid("cols exceeds u32"))?;
                let img = engine.contact_sheet(
                    &t,
                    from,
                    to,
                    count,
                    cols,
                    real(&p, "scale", 0.25)?,
                    flag(&p, "hud")?,
                )?;
                image_result(img, &p, now)
            }
            "media.analyze" => analyze::analyze(
                Path::new(required_string(&p, "mediaPath")?),
                real(&p, "noiseDb", -32.0)?,
                integer(&p, "minSilenceMs", 350)?,
            ),
            "render.start" => {
                let crf = integer(&p, "crf", 18)?;
                if !(12..=35).contains(&crf) {
                    return Err(invalid("crf must be 12..35"));
                }
                engine.export_crf = crf as u8;
                let t = timeline(&p, "timeline")?;
                let path = Path::new(required_string(&p, "outputPath")?);
                let dir = p
                    .get("cacheDir")
                    .map(|v| {
                        v.as_str()
                            .map(PathBuf::from)
                            .ok_or_else(|| invalid("cacheDir must be a string"))
                    })
                    .transpose()?
                    .unwrap_or_else(cache::default_dir);
                let report = render::render(engine, &t, path, &dir, |event| {
                    if progress_error.is_none() {
                        if let Err(e) = write_line(
                            out,
                            &json!({"jsonrpc":"2.0","method":"render.progress","params":{"requestId":id,"progress":event}}),
                        ) {
                            progress_error = Some(e);
                        }
                    }
                })?;
                Ok(serde_json::to_value(report)?)
            }
            _ => unreachable!(),
        }
    })();
    if let Some(e) = progress_error {
        return Err(e);
    }
    if notification {
        return Ok(None);
    }
    Ok(Some(match result {
        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
        Err(e) => {
            let code = if e.downcast_ref::<ParamsError>().is_some() {
                -32602
            } else {
                -32000
            };
            let data = if let Some(v) = e.downcast_ref::<schema::DocumentError>() {
                json!({"errors":v.errors})
            } else {
                json!({"message":format!("{e:#}")})
            };
            error(id, code, &e.to_string(), Some(data))
        }
    }))
}
