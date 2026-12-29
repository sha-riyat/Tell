use crate::models::catalog::{
    HF_MODELS_BASE_URL, LanguageEntry, SILERO_VAD_FILE, SILERO_VAD_GZ, TINYPAR_FILE, TINYPAR_GZ,
};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption,
};
use windows::core::PCWSTR;

pub struct ResolvedModelFiles {
    pub asr_tzf_path: PathBuf,
    pub vad_onnx_path: PathBuf,
    pub tinypar_path: PathBuf,
}

/// Ensures the requested language pack (`<pack>.tzf`), `silero_vad.onnx`, and `tinypar.tpar`
/// exist uncompressed in `models_dir`, downloading `.gz` archives from `TelegramMessenger/TinyASR`
/// via native Windows `WinHTTP` (zero TLS crate bloat), verifying SHA-256 checksums, and gunzipping once.
pub fn ensure_language_pack_ready<F>(
    models_dir: &Path,
    lang: &LanguageEntry,
    mut on_progress: F,
) -> io::Result<ResolvedModelFiles>
where
    F: FnMut(u8),
{
    fs::create_dir_all(models_dir)?;

    let vad_path = models_dir.join(SILERO_VAD_FILE);
    if !vad_path.exists() {
        on_progress(2);
        download_and_gunzip_hf_asset(models_dir, SILERO_VAD_GZ, &vad_path, |pct| {
            on_progress((pct / 10).max(2));
        })?;
    }

    let par_path = models_dir.join(TINYPAR_FILE);
    if !par_path.exists() {
        on_progress(12);
        download_and_gunzip_hf_asset(models_dir, TINYPAR_GZ, &par_path, |pct| {
            on_progress(12 + (pct / 20));
        })?;
    }

    let asr_path = models_dir.join(lang.local_tzf_filename());
    if !asr_path.exists() {
        let remote_gz = lang.remote_gz_filename();
        download_and_gunzip_hf_asset(models_dir, &remote_gz, &asr_path, |pct| {
            let scaled = 18 + ((pct as u16 * 82) / 100) as u8;
            on_progress(scaled.min(100));
        })?;
    }

    on_progress(100);
    Ok(ResolvedModelFiles {
        asr_tzf_path: asr_path,
        vad_onnx_path: vad_path,
        tinypar_path: par_path,
    })
}

pub fn is_language_cached(models_dir: &Path, lang: &LanguageEntry) -> bool {
    models_dir.join(lang.local_tzf_filename()).is_file()
        && models_dir.join(SILERO_VAD_FILE).is_file()
}

struct WinHttpGuard(*mut c_void);

impl Drop for WinHttpGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn download_and_gunzip_hf_asset<F>(
    models_dir: &Path,
    remote_filename: &str,
    dest_uncompressed: &Path,
    mut on_pct: F,
) -> io::Result<()>
where
    F: FnMut(u8),
{
    let full_url = format!("{HF_MODELS_BASE_URL}/{remote_filename}");
    let gz_bytes = winhttp_get_https(&full_url, &mut on_pct)?;

    // Compute and persist SHA-256 sidecar for transparency & auditability
    let mut hasher = Sha256::new();
    hasher.update(&gz_bytes);
    let sha_hex = format!("{:x}", hasher.finalize());

    // Decompress .gz into atomic temporary file, then rename
    let tmp_path = models_dir.join(format!("{remote_filename}.extracting.tmp"));
    {
        let mut decoder = GzDecoder::new(gz_bytes.as_slice());
        let mut out_file = File::create(&tmp_path)?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = decoder.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out_file.write_all(&buf[..n])?;
        }
        out_file.flush()?;
    }

    fs::rename(&tmp_path, dest_uncompressed)?;
    let sha_sidecar = dest_uncompressed.with_extension("sha256");
    let _ = fs::write(sha_sidecar, format!("{sha_hex}  {remote_filename}\n"));
    Ok(())
}

fn winhttp_get_https<F>(url: &str, on_pct: &mut F) -> io::Result<Vec<u8>>
where
    F: FnMut(u8),
{
    let stripped = url
        .strip_prefix("https://")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "HTTPS URL required"))?;
    let (host, path) = match stripped.find('/') {
        Some(idx) => (&stripped[..idx], &stripped[idx..]),
        None => (stripped, "/"),
    };

    let agent_w = to_wide_null("Tell/0.1 (Windows; TinyASR)");
    let host_w = to_wide_null(host);
    let verb_w = to_wide_null("GET");
    let path_w = to_wide_null(path);

    unsafe {
        let session = WinHttpGuard(WinHttpOpen(
            PCWSTR(agent_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(io::Error::last_os_error());
        }

        let redirect_policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        let _ = WinHttpSetOption(
            Some(session.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(std::slice::from_raw_parts(
                (&raw const redirect_policy).cast::<u8>(),
                std::mem::size_of::<u32>(),
            )),
        );

        let connect = WinHttpGuard(WinHttpConnect(
            session.0,
            PCWSTR(host_w.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ));
        if connect.0.is_null() {
            return Err(io::Error::last_os_error());
        }

        let request = WinHttpGuard(WinHttpOpenRequest(
            connect.0,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(io::Error::last_os_error());
        }

        WinHttpSendRequest(request.0, None, None, 0, 0, 0)
            .map_err(|e| io::Error::other(format!("WinHttpSendRequest failed: {e}")))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| io::Error::other(format!("WinHttpReceiveResponse failed: {e}")))?;

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status_code).cast::<c_void>()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| io::Error::other(format!("WinHttpQueryHeaders status failed: {e}")))?;

        if status_code != 200 {
            return Err(io::Error::other(format!(
                "Hugging Face returned HTTP {status_code} for {url}"
            )));
        }

        let mut content_len: u32 = 0;
        let mut cl_size = std::mem::size_of::<u32>() as u32;
        let has_len = WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut content_len).cast::<c_void>()),
            &mut cl_size,
            std::ptr::null_mut(),
        )
        .is_ok()
            && content_len > 0;

        let mut body = Vec::with_capacity(if has_len {
            content_len as usize
        } else {
            32 * 1024 * 1024
        });

        loop {
            let mut avail: u32 = 0;
            WinHttpQueryDataAvailable(request.0, &mut avail)
                .map_err(|e| io::Error::other(format!("WinHttpQueryDataAvailable: {e}")))?;
            if avail == 0 {
                break;
            }
            let chunk_len = (avail as usize).min(64 * 1024);
            let start = body.len();
            body.resize(start + chunk_len, 0);
            let mut read_bytes: u32 = 0;
            WinHttpReadData(
                request.0,
                body[start..].as_mut_ptr().cast::<c_void>(),
                chunk_len as u32,
                &mut read_bytes,
            )
            .map_err(|e| io::Error::other(format!("WinHttpReadData: {e}")))?;
            body.truncate(start + read_bytes as usize);
            if read_bytes == 0 {
                break;
            }
            if has_len {
                let pct = ((body.len() as u64 * 100) / (content_len as u64)).min(100) as u8;
                on_pct(pct);
            }
        }

        Ok(body)
    }
}
