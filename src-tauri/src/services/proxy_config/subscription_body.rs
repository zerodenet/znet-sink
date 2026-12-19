//! Only subscription downloads opt in. Keep the original HTTP lease alive through decoding.
use super::*;
use crate::state::sync_registry::SyncToken;
use std::io::Read;
use std::sync::Weak;
use znet_client_capabilities::network::Response;
use znet_client_core::capability::Lease;

fn invalid(kind: MainFailure, message: &'static str) -> AppError {
    main_failure(AppError::invalid_argument(message), kind)
}

pub(super) fn decode(
    response: &mut Response,
    limit: usize,
    lease: &Lease,
    token: &Weak<SyncToken>,
) -> AppResult<()> {
    decode_counted(response, &mut { limit }, lease, token)
}

/// Debit bytes as they are decoded, including partial output of corrupt gzip.
pub(super) fn decode_counted(
    response: &mut Response,
    remaining: &mut usize,
    lease: &Lease,
    token: &Weak<SyncToken>,
) -> AppResult<()> {
    let limit = *remaining;
    let check = || {
        let failure = |kind| main_failure(AppError::internal("订阅读取已取消或超时，请重试"), kind);
        lease
            .check(None)
            .map_err(|e| failure(capability_failure(e, None)))?;
        if token.upgrade().is_some_and(|t| t.is_valid()) {
            Ok(())
        } else {
            Err(failure(MainFailure::DecodeCancelled))
        }
    };
    let valid = || check().is_ok();
    check()?;
    let too_large = || {
        invalid(
            MainFailure::TooLarge,
            "订阅响应超过大小上限，请精简订阅后重试",
        )
    };
    if response.body.len() > MAX_SUBSCRIPTION_BYTES {
        return Err(too_large());
    }
    let encoding = response
        .headers
        .get("content-encoding")
        .map_or("identity", |s| s.trim());
    if encoding.eq_ignore_ascii_case("identity") {
        *remaining = remaining.saturating_sub(response.body.len());
        return if response.body.len() <= limit {
            Ok(())
        } else {
            Err(too_large())
        };
    }
    if !encoding.eq_ignore_ascii_case("gzip") {
        return Err(invalid(
            MainFailure::Encoding,
            "不支持此订阅响应编码，请让提供方返回未压缩或 gzip 内容",
        ));
    }

    // Check input as well as output: empty gzip members can consume wire bytes
    // without ever yielding a decoded chunk. Read to EOF to validate all trailers.
    let mut decoder = flate2::read::MultiGzDecoder::new(CheckedInput {
        bytes: &response.body,
        valid: &valid,
    });
    let mut decoded = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let result = decoder.read(&mut chunk);
        check()?;
        let n = result.map_err(|_| {
            invalid(
                MainFailure::Gzip,
                "订阅 gzip 数据损坏或不完整，请重新获取订阅",
            )
        })?;
        if n == 0 {
            break;
        }
        *remaining = remaining.saturating_sub(n);
        if n > limit - decoded.len() {
            return Err(too_large());
        }
        // A partial member or a shared provider budget need not be a power of two.
        // Don't let Vec's geometric growth reserve past the remaining allowance.
        if decoded.len() + n > decoded.capacity() {
            let capacity = (decoded.len() + n).next_power_of_two().min(limit);
            decoded
                .try_reserve_exact(capacity - decoded.len())
                .map_err(|_| too_large())?;
        }
        decoded.extend_from_slice(&chunk[..n]);
    }
    response.body = decoded;
    Ok(())
}

struct CheckedInput<'a> {
    bytes: &'a [u8],
    valid: &'a dyn Fn() -> bool,
}

impl Read for CheckedInput<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !(self.valid)() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.bytes.read(buf)
    }
}

pub(super) fn text(body: Vec<u8>) -> AppResult<String> {
    let bytes = body
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(&body)
        .trim_ascii_start();
    for prefix in [b"<!doctype html".as_slice(), b"<html", b"<head", b"<body"] {
        if bytes
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            && bytes
                .get(prefix.len())
                .is_some_and(|c| *c == b'>' || c.is_ascii_whitespace())
        {
            return Err(invalid(
                MainFailure::Html,
                "订阅返回了 HTML 网页，请检查订阅是否失效，并使用客户端订阅链接而非登录页",
            ));
        }
    }
    String::from_utf8(body).map_err(|_| {
        invalid(
            MainFailure::Utf8,
            "订阅内容不是 UTF-8 文本，请检查订阅链接和响应编码",
        )
    })
}
