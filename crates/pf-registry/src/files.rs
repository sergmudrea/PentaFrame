//! Files for brain tasks: a computer (the personal agent, another farm) sends
//! inputs to this farm and takes the results back. Each caller (admin or a
//! chat key) has its own folder; paths inside are plain relative names.

use crate::*;
use axum::body::Body;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

/// <registry state dir>/brain-files
pub fn root(st: &AppState) -> std::path::PathBuf {
    std::path::Path::new(&st.cfg.db_path).parent().unwrap_or(std::path::Path::new("/var/lib/pf-registry")).join("brain-files")
}

/// "job1/in/video.mp4": letters, digits, '.', '-', '_' per part, no "..", up to 8 levels.
pub fn safe_rel(p: &str) -> Option<std::path::PathBuf> {
    let parts: Vec<&str> = p.trim_matches('/').split('/').filter(|x| !x.is_empty()).collect();
    let ok = !parts.is_empty()
        && parts.len() <= 8
        && parts.iter().all(|x| x.len() <= 120 && !x.starts_with('.') && x.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_')));
    ok.then(|| parts.iter().collect())
}

/// A file name made safe for safe_rel.
pub fn clean_name(n: &str) -> String {
    let s: String = n.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    let s = s.trim_start_matches('.').to_string();
    if s.is_empty() {
        "file".into()
    } else {
        s.chars().take(120).collect()
    }
}

fn place(st: &AppState, who: &str, path: &str) -> Result<std::path::PathBuf, AppError> {
    let rel = safe_rel(path).ok_or_else(|| err(StatusCode::BAD_REQUEST, "bad file path: letters, digits, . - _ and /"))?;
    Ok(root(st).join(clean_name(who)).join(rel))
}

/// PUT: stores the request body; answers with the absolute path on this farm.
pub async fn put(State(st): State<Shared>, Path(path): Path<String>, headers: HeaderMap, body: Body) -> ApiResult<serde_json::Value> {
    let who = chat::caller(&st, &headers)?;
    let dest = place(&st, &who, &path)?;
    if let Some(d) = dest.parent() {
        tokio::fs::create_dir_all(d).await.map_err(anyhow::Error::from)?;
    }
    let tmp = dest.with_extension("part");
    let mut f = tokio::fs::File::create(&tmp).await.map_err(anyhow::Error::from)?;
    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| err(StatusCode::BAD_REQUEST, &format!("upload broke off: {e}")))?;
        size += chunk.len() as u64;
        f.write_all(&chunk).await.map_err(anyhow::Error::from)?;
    }
    f.flush().await.map_err(anyhow::Error::from)?;
    tokio::fs::rename(&tmp, &dest).await.map_err(anyhow::Error::from)?;
    tracing::info!(path = %dest.display(), size, "file received");
    Ok(Json(serde_json::json!({ "path": dest, "size": size })))
}

/// GET: a file (streamed) or a folder listing as JSON.
pub async fn get(State(st): State<Shared>, Path(path): Path<String>, headers: HeaderMap) -> Result<Response, AppError> {
    let who = chat::caller(&st, &headers)?;
    let p = place(&st, &who, &path)?;
    let meta = tokio::fs::metadata(&p).await.map_err(|_| err(StatusCode::NOT_FOUND, "no such file"))?;
    if meta.is_dir() {
        let mut list = vec![];
        let mut rd = tokio::fs::read_dir(&p).await.map_err(anyhow::Error::from)?;
        while let Ok(Some(e)) = rd.next_entry().await {
            let m = e.metadata().await.map_err(anyhow::Error::from)?;
            list.push(serde_json::json!({"name": e.file_name().to_string_lossy(), "dir": m.is_dir(), "size": m.len()}));
        }
        return Ok(Json(serde_json::json!({ "files": list })).into_response());
    }
    let f = tokio::fs::File::open(&p).await.map_err(anyhow::Error::from)?;
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(f));
    Ok(([(axum::http::header::CONTENT_LENGTH, meta.len().to_string())], body).into_response())
}

/// The personal agent's side of farm_task: send inputs, then fetch the results.
pub struct Transfer {
    pub http: reqwest::Client,
    pub base: String,
    pub token: String,
    pub job: String,
}

impl Transfer {
    /// Uploads local files to <job>/in/; returns the farm's folder for this job.
    pub async fn send(&self, paths: &[String]) -> anyhow::Result<String> {
        let mut farm_dir = String::new();
        for p in paths {
            let name = clean_name(std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default().as_str());
            let f = tokio::fs::File::open(p).await.with_context(|| format!("reading {p}"))?;
            let len = f.metadata().await?.len();
            let r: serde_json::Value = self
                .http
                .put(format!("{}/api/v1/brain/files/{}/in/{name}", self.base, self.job))
                .bearer_auth(&self.token)
                .header("content-length", len)
                .body(reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(f)))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let at = r["path"].as_str().unwrap_or("");
            farm_dir = std::path::Path::new(at).parent().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_default();
        }
        Ok(farm_dir)
    }

    /// Downloads every file in <job>/out/ into `dest`; returns their local paths.
    pub async fn fetch(&self, dest: &std::path::Path) -> anyhow::Result<Vec<String>> {
        let url = format!("{}/api/v1/brain/files/{}/out", self.base, self.job);
        let r = self.http.get(&url).bearer_auth(&self.token).send().await?;
        if r.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(vec![]);
        }
        let list: serde_json::Value = r.error_for_status()?.json().await?;
        tokio::fs::create_dir_all(dest).await?;
        let mut got = vec![];
        for f in list["files"].as_array().into_iter().flatten().filter(|f| f["dir"] == false) {
            let name = clean_name(f["name"].as_str().unwrap_or("file"));
            let mut resp = self.http.get(format!("{url}/{name}")).bearer_auth(&self.token).send().await?.error_for_status()?;
            let path = dest.join(&name);
            let mut out = tokio::fs::File::create(&path).await?;
            while let Some(chunk) = resp.chunk().await? {
                out.write_all(&chunk).await?;
            }
            got.push(path.display().to_string());
        }
        Ok(got)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert!(safe_rel("job1/in/video.mp4").is_some());
        assert!(safe_rel("../etc/passwd").is_none());
        assert!(safe_rel("a/./b").is_none());
        assert!(safe_rel("a/.hidden").is_none());
        assert!(safe_rel("").is_none());
        assert_eq!(clean_name("Мой отчёт (1).pdf"), "Мой_отчёт__1_.pdf");
        assert_eq!(clean_name("..x"), "x");
    }
}
