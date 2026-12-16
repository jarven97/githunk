use githunk_remote_proto::*;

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
