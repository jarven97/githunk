use githunk_plugin_remote_proto::*;

#[test]
fn framing_round_trips_uncompressed_and_compressed() {
    let payload = RequestEnvelope {
        id: 42,
        request: RpcRequest::Commit {
            repo_path: "/repo".to_owned(),
            message: "feat: hello ".repeat(200),
        },
    };

    let raw_frame = encode_frame(&payload, false).unwrap();
    assert_eq!(raw_frame[4], 0);
    let decoded: RequestEnvelope = decode_frame(&raw_frame).unwrap();
    assert_eq!(decoded, payload);

    #[cfg(all(feature = "compression", not(target_family = "wasm")))]
    {
        let zstd_frame = encode_frame(&payload, true).unwrap();
        assert_eq!(zstd_frame[4], FLAG_ZSTD);
        assert!(zstd_frame.len() < raw_frame.len());
        let decoded_zstd: RequestEnvelope = decode_frame(&zstd_frame).unwrap();
        assert_eq!(decoded_zstd, payload);

        let large_bytes = vec![0x41u8; 8192];
        let large_zstd = encode_frame(&large_bytes, true).unwrap();
        assert!(large_zstd.len() < 1024);
        assert!(matches!(
            decode_frame_with_limit::<Vec<u8>>(&large_zstd, 1024),
            Err(FrameError::TooLarge { .. })
        ));
    }

    #[cfg(feature = "deflate")]
    {
        let deflate_frame = encode_frame_with(&payload, CompressionMode::Deflate).unwrap();
        assert_eq!(deflate_frame[4], FLAG_DEFLATE);
        assert!(deflate_frame.len() < raw_frame.len());
        let decoded_deflate: RequestEnvelope = decode_frame(&deflate_frame).unwrap();
        assert_eq!(decoded_deflate, payload);
    }
}

#[test]
fn framing_rejects_oversized_and_truncated_frames() {
    let mut header = Vec::new();
    header.extend_from_slice(&((MAX_FRAME_SIZE as u32) + 1).to_le_bytes());
    header.push(0);
    assert!(matches!(
        decode_frame::<RequestEnvelope>(&header),
        Err(FrameError::TooLarge { .. })
    ));

    assert!(matches!(
        decode_frame::<RequestEnvelope>(&[1, 2, 3]),
        Err(FrameError::TruncatedHeader { got: 3 })
    ));

    let mut truncated = Vec::new();
    truncated.extend_from_slice(&10u32.to_le_bytes());
    truncated.push(0);
    truncated.extend_from_slice(&[1, 2, 3]);
    assert!(matches!(
        decode_frame::<RequestEnvelope>(&truncated),
        Err(FrameError::TruncatedPayload {
            expected: 10,
            got: 3
        })
    ));
}

#[test]
fn framing_streams_through_read_write_cursor() {
    let env = ResponseEnvelope {
        id: 7,
        result: Ok(RpcResponse::HeadHex(Some("deadbeef".to_owned()))),
    };
    let mut buf = Vec::new();
    write_frame_to(&mut buf, &env, false).unwrap();
    let mut cursor = std::io::Cursor::new(buf);
    let got: Option<ResponseEnvelope> = read_frame_from(&mut cursor).unwrap();
    assert_eq!(got, Some(env));
    let eof: Option<ResponseEnvelope> = read_frame_from(&mut cursor).unwrap();
    assert_eq!(eof, None);
}

#[test]
fn frame_decoder_handles_chunked_and_coalesced_frames() {
    let first = RequestEnvelope {
        id: 1,
        request: RpcRequest::Ping,
    };
    let second = RequestEnvelope {
        id: 2,
        request: RpcRequest::OpenRepo {
            path: "/workspace/repo".to_owned(),
        },
    };
    let mut stream = encode_frame(&first, false).unwrap();
    stream.extend_from_slice(&encode_frame(&second, false).unwrap());

    let mut decoder = FrameDecoder::with_capacity(64);
    let mut decoded = Vec::new();
    for chunk in stream.chunks(3) {
        decoder.push(chunk);
        while let Some(msg) = decoder
            .try_decode_next::<RequestEnvelope>(MAX_FRAME_SIZE)
            .unwrap()
        {
            decoded.push(msg);
        }
    }
    assert_eq!(decoded, vec![first, second]);
    assert!(!decoder.has_pending_bytes());

    // Enforces caller-supplied frame size limit.
    let big = RequestEnvelope {
        id: 3,
        request: RpcRequest::Commit {
            repo_path: "/repo".to_owned(),
            message: "x".repeat(512),
        },
    };
    let big_bytes = encode_frame(&big, false).unwrap();
    decoder.push(&big_bytes);
    assert!(matches!(
        decoder.try_decode_next::<RequestEnvelope>(128),
        Err(FrameError::TooLarge { .. })
    ));
}

#[cfg(feature = "deflate")]
#[test]
fn framing_rejects_deflate_bomb_unsupported_flags_and_corrupt_streams() {
    let huge = vec![0x42u8; 16 * 1024];
    let deflated = encode_frame_with(&huge, CompressionMode::Deflate).unwrap();
    assert_eq!(deflated[4], FLAG_DEFLATE);
    assert!(deflated.len() < 1024);
    assert!(matches!(
        decode_frame_with_limit::<Vec<u8>>(&deflated, 1024),
        Err(FrameError::TooLarge { .. })
    ));

    let mut bad_flag = encode_frame(&RpcRequest::Ping, false).unwrap();
    bad_flag[4] = 0x80;
    assert!(matches!(
        decode_frame::<RpcRequest>(&bad_flag),
        Err(FrameError::UnsupportedFlags { flags: 0x80 })
    ));

    let mut corrupt_deflate = Vec::new();
    corrupt_deflate.extend_from_slice(&4u32.to_le_bytes());
    corrupt_deflate.push(FLAG_DEFLATE);
    corrupt_deflate.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x01]);
    assert!(matches!(
        decode_frame::<Vec<u8>>(&corrupt_deflate),
        Err(FrameError::Compression(_))
    ));

    let mut spoofed_header = Vec::new();
    spoofed_header.extend_from_slice(&(1024u32 * 1024).to_le_bytes());
    spoofed_header.push(0);
    let mut cursor = std::io::Cursor::new(spoofed_header);
    assert!(matches!(
        read_frame_from_with_limit::<_, Vec<u8>>(&mut cursor, 4096),
        Err(FrameError::TooLarge { .. })
    ));
}

#[test]
fn path_safety_rejects_ntfs_trailing_dots_and_ads_colons() {
    assert!(validate_repo_relative_path(".git./config").is_err());
    assert!(validate_repo_relative_path(".git /config").is_err());
    assert!(validate_repo_relative_path("foo:bar.txt").is_err());
    assert!(validate_repo_relative_path("src/main.rs").is_ok());
}
