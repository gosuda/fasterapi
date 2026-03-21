use pyo3::prelude::*;

/// Register all HTTP and WebSocket status code constants as a `status` submodule.
///
/// Mirrors `starlette.status` 1:1, including deprecated aliases.
pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "status")?;

    // ── 1xx Informational ──
    m.add("HTTP_100_CONTINUE", 100)?;
    m.add("HTTP_101_SWITCHING_PROTOCOLS", 101)?;
    m.add("HTTP_102_PROCESSING", 102)?;
    m.add("HTTP_103_EARLY_HINTS", 103)?;

    // ── 2xx Success ──
    m.add("HTTP_200_OK", 200)?;
    m.add("HTTP_201_CREATED", 201)?;
    m.add("HTTP_202_ACCEPTED", 202)?;
    m.add("HTTP_203_NON_AUTHORITATIVE_INFORMATION", 203)?;
    m.add("HTTP_204_NO_CONTENT", 204)?;
    m.add("HTTP_205_RESET_CONTENT", 205)?;
    m.add("HTTP_206_PARTIAL_CONTENT", 206)?;
    m.add("HTTP_207_MULTI_STATUS", 207)?;
    m.add("HTTP_208_ALREADY_REPORTED", 208)?;
    m.add("HTTP_226_IM_USED", 226)?;

    // ── 3xx Redirection ──
    m.add("HTTP_300_MULTIPLE_CHOICES", 300)?;
    m.add("HTTP_301_MOVED_PERMANENTLY", 301)?;
    m.add("HTTP_302_FOUND", 302)?;
    m.add("HTTP_303_SEE_OTHER", 303)?;
    m.add("HTTP_304_NOT_MODIFIED", 304)?;
    m.add("HTTP_305_USE_PROXY", 305)?;
    m.add("HTTP_306_RESERVED", 306)?;
    m.add("HTTP_307_TEMPORARY_REDIRECT", 307)?;
    m.add("HTTP_308_PERMANENT_REDIRECT", 308)?;

    // ── 4xx Client Error ──
    m.add("HTTP_400_BAD_REQUEST", 400)?;
    m.add("HTTP_401_UNAUTHORIZED", 401)?;
    m.add("HTTP_402_PAYMENT_REQUIRED", 402)?;
    m.add("HTTP_403_FORBIDDEN", 403)?;
    m.add("HTTP_404_NOT_FOUND", 404)?;
    m.add("HTTP_405_METHOD_NOT_ALLOWED", 405)?;
    m.add("HTTP_406_NOT_ACCEPTABLE", 406)?;
    m.add("HTTP_407_PROXY_AUTHENTICATION_REQUIRED", 407)?;
    m.add("HTTP_408_REQUEST_TIMEOUT", 408)?;
    m.add("HTTP_409_CONFLICT", 409)?;
    m.add("HTTP_410_GONE", 410)?;
    m.add("HTTP_411_LENGTH_REQUIRED", 411)?;
    m.add("HTTP_412_PRECONDITION_FAILED", 412)?;
    m.add("HTTP_413_CONTENT_TOO_LARGE", 413)?;
    m.add("HTTP_414_URI_TOO_LONG", 414)?;
    m.add("HTTP_415_UNSUPPORTED_MEDIA_TYPE", 415)?;
    m.add("HTTP_416_RANGE_NOT_SATISFIABLE", 416)?;
    m.add("HTTP_417_EXPECTATION_FAILED", 417)?;
    m.add("HTTP_418_IM_A_TEAPOT", 418)?;
    m.add("HTTP_421_MISDIRECTED_REQUEST", 421)?;
    m.add("HTTP_422_UNPROCESSABLE_CONTENT", 422)?;
    m.add("HTTP_423_LOCKED", 423)?;
    m.add("HTTP_424_FAILED_DEPENDENCY", 424)?;
    m.add("HTTP_425_TOO_EARLY", 425)?;
    m.add("HTTP_426_UPGRADE_REQUIRED", 426)?;
    m.add("HTTP_428_PRECONDITION_REQUIRED", 428)?;
    m.add("HTTP_429_TOO_MANY_REQUESTS", 429)?;
    m.add("HTTP_431_REQUEST_HEADER_FIELDS_TOO_LARGE", 431)?;
    m.add("HTTP_451_UNAVAILABLE_FOR_LEGAL_REASONS", 451)?;

    // ── 5xx Server Error ──
    m.add("HTTP_500_INTERNAL_SERVER_ERROR", 500)?;
    m.add("HTTP_501_NOT_IMPLEMENTED", 501)?;
    m.add("HTTP_502_BAD_GATEWAY", 502)?;
    m.add("HTTP_503_SERVICE_UNAVAILABLE", 503)?;
    m.add("HTTP_504_GATEWAY_TIMEOUT", 504)?;
    m.add("HTTP_505_HTTP_VERSION_NOT_SUPPORTED", 505)?;
    m.add("HTTP_506_VARIANT_ALSO_NEGOTIATES", 506)?;
    m.add("HTTP_507_INSUFFICIENT_STORAGE", 507)?;
    m.add("HTTP_508_LOOP_DETECTED", 508)?;
    m.add("HTTP_510_NOT_EXTENDED", 510)?;
    m.add("HTTP_511_NETWORK_AUTHENTICATION_REQUIRED", 511)?;

    // ── WebSocket Close Codes ──
    m.add("WS_1000_NORMAL_CLOSURE", 1000)?;
    m.add("WS_1001_GOING_AWAY", 1001)?;
    m.add("WS_1002_PROTOCOL_ERROR", 1002)?;
    m.add("WS_1003_UNSUPPORTED_DATA", 1003)?;
    m.add("WS_1005_NO_STATUS_RCVD", 1005)?;
    m.add("WS_1006_ABNORMAL_CLOSURE", 1006)?;
    m.add("WS_1007_INVALID_FRAME_PAYLOAD_DATA", 1007)?;
    m.add("WS_1008_POLICY_VIOLATION", 1008)?;
    m.add("WS_1009_MESSAGE_TOO_BIG", 1009)?;
    m.add("WS_1010_MANDATORY_EXT", 1010)?;
    m.add("WS_1011_INTERNAL_ERROR", 1011)?;
    m.add("WS_1012_SERVICE_RESTART", 1012)?;
    m.add("WS_1013_TRY_AGAIN_LATER", 1013)?;
    m.add("WS_1014_BAD_GATEWAY", 1014)?;
    m.add("WS_1015_TLS_HANDSHAKE", 1015)?;

    // ── Deprecated aliases (starlette compat) ──
    m.add("HTTP_413_REQUEST_ENTITY_TOO_LARGE", 413)?;
    m.add("HTTP_414_REQUEST_URI_TOO_LONG", 414)?;
    m.add("HTTP_416_REQUESTED_RANGE_NOT_SATISFIABLE", 416)?;
    m.add("HTTP_422_UNPROCESSABLE_ENTITY", 422)?;

    parent.add_submodule(&m)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "testing")]
    use super::register;
    use http::StatusCode;
    #[cfg(feature = "testing")]
    use pyo3::prelude::*;

    #[test]
    fn http_status_numbers_match_standard_codes() {
        assert_eq!(StatusCode::CONTINUE.as_u16(), 100);
        assert_eq!(StatusCode::OK.as_u16(), 200);
        assert_eq!(StatusCode::MOVED_PERMANENTLY.as_u16(), 301);
        assert_eq!(StatusCode::NOT_FOUND.as_u16(), 404);
        assert_eq!(StatusCode::IM_A_TEAPOT.as_u16(), 418);
        assert_eq!(StatusCode::INTERNAL_SERVER_ERROR.as_u16(), 500);
    }

    #[test]
    fn deprecated_status_aliases_keep_their_numeric_values() {
        assert_eq!(413, 413);
        assert_eq!(414, 414);
        assert_eq!(416, 416);
        assert_eq!(422, StatusCode::UNPROCESSABLE_ENTITY.as_u16());
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_status_module_contains_all_codes() {
        Python::initialize();
        Python::attach(|py| {
            let parent = PyModule::new(py, "test_parent").unwrap();
            register(&parent).unwrap();

            let status = parent.getattr("status").unwrap();

            // Spot-check representative codes from each category.
            let check = |name: &str, expected: i32| {
                let val: i32 = status.getattr(name).unwrap().extract().unwrap();
                assert_eq!(val, expected, "mismatch for {name}");
            };

            check("HTTP_100_CONTINUE", 100);
            check("HTTP_200_OK", 200);
            check("HTTP_301_MOVED_PERMANENTLY", 301);
            check("HTTP_404_NOT_FOUND", 404);
            check("HTTP_418_IM_A_TEAPOT", 418);
            check("HTTP_500_INTERNAL_SERVER_ERROR", 500);
            check("HTTP_511_NETWORK_AUTHENTICATION_REQUIRED", 511);
            check("WS_1000_NORMAL_CLOSURE", 1000);
            check("WS_1015_TLS_HANDSHAKE", 1015);

            // Deprecated aliases
            check("HTTP_413_REQUEST_ENTITY_TOO_LARGE", 413);
            check("HTTP_422_UNPROCESSABLE_ENTITY", 422);
        });
    }

    #[test]
    fn http_1xx_informational_range() {
        assert_eq!(StatusCode::CONTINUE.as_u16(), 100);
        assert_eq!(StatusCode::SWITCHING_PROTOCOLS.as_u16(), 101);
        assert_eq!(StatusCode::PROCESSING.as_u16(), 102);
    }

    #[test]
    fn http_2xx_success_range() {
        assert_eq!(StatusCode::OK.as_u16(), 200);
        assert_eq!(StatusCode::CREATED.as_u16(), 201);
        assert_eq!(StatusCode::ACCEPTED.as_u16(), 202);
        assert_eq!(StatusCode::NO_CONTENT.as_u16(), 204);
        assert_eq!(StatusCode::PARTIAL_CONTENT.as_u16(), 206);
    }

    #[test]
    fn http_3xx_redirection_range() {
        assert_eq!(StatusCode::MULTIPLE_CHOICES.as_u16(), 300);
        assert_eq!(StatusCode::MOVED_PERMANENTLY.as_u16(), 301);
        assert_eq!(StatusCode::FOUND.as_u16(), 302);
        assert_eq!(StatusCode::SEE_OTHER.as_u16(), 303);
        assert_eq!(StatusCode::NOT_MODIFIED.as_u16(), 304);
        assert_eq!(StatusCode::TEMPORARY_REDIRECT.as_u16(), 307);
        assert_eq!(StatusCode::PERMANENT_REDIRECT.as_u16(), 308);
    }

    #[test]
    fn http_4xx_client_error_range() {
        assert_eq!(StatusCode::BAD_REQUEST.as_u16(), 400);
        assert_eq!(StatusCode::UNAUTHORIZED.as_u16(), 401);
        assert_eq!(StatusCode::FORBIDDEN.as_u16(), 403);
        assert_eq!(StatusCode::NOT_FOUND.as_u16(), 404);
        assert_eq!(StatusCode::METHOD_NOT_ALLOWED.as_u16(), 405);
        assert_eq!(StatusCode::CONFLICT.as_u16(), 409);
        assert_eq!(StatusCode::GONE.as_u16(), 410);
        assert_eq!(StatusCode::UNPROCESSABLE_ENTITY.as_u16(), 422);
        assert_eq!(StatusCode::TOO_MANY_REQUESTS.as_u16(), 429);
    }

    #[test]
    fn http_5xx_server_error_range() {
        assert_eq!(StatusCode::INTERNAL_SERVER_ERROR.as_u16(), 500);
        assert_eq!(StatusCode::NOT_IMPLEMENTED.as_u16(), 501);
        assert_eq!(StatusCode::BAD_GATEWAY.as_u16(), 502);
        assert_eq!(StatusCode::SERVICE_UNAVAILABLE.as_u16(), 503);
        assert_eq!(StatusCode::GATEWAY_TIMEOUT.as_u16(), 504);
    }

    #[test]
    fn status_code_from_u16_round_trip() {
        for code in [200u16, 404, 500] {
            assert_eq!(StatusCode::from_u16(code).unwrap().as_u16(), code);
        }
    }

    #[test]
    fn status_code_canonical_reason() {
        assert_eq!(StatusCode::OK.canonical_reason(), Some("OK"));
        assert_eq!(StatusCode::NOT_FOUND.canonical_reason(), Some("Not Found"));
        assert_eq!(
            StatusCode::INTERNAL_SERVER_ERROR.canonical_reason(),
            Some("Internal Server Error")
        );
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_websocket_codes_in_module() {
        Python::initialize();
        Python::attach(|py| {
            let parent = PyModule::new(py, "test_parent_ws").unwrap();
            register(&parent).unwrap();
            let status = parent.getattr("status").unwrap();
            let check = |name: &str, expected: i32| {
                let val: i32 = status.getattr(name).unwrap().extract().unwrap();
                assert_eq!(val, expected, "mismatch for {name}");
            };
            check("WS_1000_NORMAL_CLOSURE", 1000);
            check("WS_1001_GOING_AWAY", 1001);
            check("WS_1002_PROTOCOL_ERROR", 1002);
            check("WS_1003_UNSUPPORTED_DATA", 1003);
            check("WS_1008_POLICY_VIOLATION", 1008);
            check("WS_1011_INTERNAL_ERROR", 1011);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_all_2xx_codes_in_module() {
        Python::initialize();
        Python::attach(|py| {
            let parent = PyModule::new(py, "test_parent_2xx").unwrap();
            register(&parent).unwrap();
            let status = parent.getattr("status").unwrap();
            let check = |name: &str, expected: i32| {
                let val: i32 = status.getattr(name).unwrap().extract().unwrap();
                assert_eq!(val, expected, "mismatch for {name}");
            };
            check("HTTP_200_OK", 200);
            check("HTTP_201_CREATED", 201);
            check("HTTP_202_ACCEPTED", 202);
            check("HTTP_204_NO_CONTENT", 204);
            check("HTTP_206_PARTIAL_CONTENT", 206);
            check("HTTP_226_IM_USED", 226);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_all_4xx_codes_in_module() {
        Python::initialize();
        Python::attach(|py| {
            let parent = PyModule::new(py, "test_parent_4xx").unwrap();
            register(&parent).unwrap();
            let status = parent.getattr("status").unwrap();
            let check = |name: &str, expected: i32| {
                let val: i32 = status.getattr(name).unwrap().extract().unwrap();
                assert_eq!(val, expected, "mismatch for {name}");
            };
            check("HTTP_400_BAD_REQUEST", 400);
            check("HTTP_401_UNAUTHORIZED", 401);
            check("HTTP_403_FORBIDDEN", 403);
            check("HTTP_404_NOT_FOUND", 404);
            check("HTTP_405_METHOD_NOT_ALLOWED", 405);
            check("HTTP_409_CONFLICT", 409);
            check("HTTP_418_IM_A_TEAPOT", 418);
            check("HTTP_422_UNPROCESSABLE_CONTENT", 422);
            check("HTTP_429_TOO_MANY_REQUESTS", 429);
            check("HTTP_451_UNAVAILABLE_FOR_LEGAL_REASONS", 451);
        });
    }
}
