//! Tests of Property Exchange's data, apart from any device:
//! - Chunks fit the largest SysEx exactly, carry the header first and alone,
//!   number from 1, and refuse a header that can't fit, a count past 14
//!   bits, or data that no chunk has room for. Data that fits beside the
//!   header is one chunk.
//! - Mcoded7 round trips any bytes, as 7-bit bytes of the length that it
//!   gives, and lays out the common rules' example as they do.
//! - Each encoding round trips, and decoding refuses bytes past 7 bits,
//!   Mcoded7 that ends early, bytes that aren't zlib, and data past the cap.
//! - A header writes its first property as the common rules ask, escapes
//!   what isn't 7-bit ASCII, and reads back as itself, and reading refuses a
//!   property of the wrong type.
//! - The status codes that a reply may carry.

#![cfg(feature = "pe")]

use hapto_ci::property::{
    CHUNK_OVERHEAD, ChunkError, Chunks, Command, DataError, Encoding, Header, HeaderError, mcoded7,
    status,
};
use proptest::prelude::*;

#[test]
fn chunks_fit_the_largest_sysex_to_the_byte() {
    let header = br#"{"status":200}"#;
    let data: Vec<u8> = (0..1000_u16).map(|byte| (byte % 0x80) as u8).collect();
    for max_sysex in [128_u32, 129, 512, 4096] {
        let chunks: Vec<_> = Chunks::new(9, header, &data, max_sysex)
            .expect("chunks")
            .collect();
        let mut joined = Vec::new();
        for (index, chunk) in chunks.iter().enumerate() {
            let size = CHUNK_OVERHEAD + chunk.header.len() + chunk.data.len();
            assert!(size <= max_sysex as usize);
            if index + 1 < chunks.len() {
                assert_eq!(size, max_sysex as usize, "every chunk but the last is full");
            }
            assert_eq!(chunk.header.is_empty(), index > 0);
            assert_eq!((chunk.request, usize::from(chunk.chunk)), (9, index + 1));
            assert_eq!(usize::from(chunk.chunks), chunks.len());
            joined.extend_from_slice(chunk.data);
        }
        assert_eq!(joined, data);
    }
}

#[test]
fn a_message_without_data_or_with_data_that_fits_is_one_chunk() {
    let header = br#"{"resource":"DeviceInfo"}"#;
    let one: Vec<_> = Chunks::new(0, header, b"", 128).expect("a chunk").collect();
    assert_eq!(one.len(), 1);
    assert_eq!((one[0].chunks, one[0].chunk, one[0].data), (1, 1, &b""[..]));
    let room = 128 - CHUNK_OVERHEAD - header.len();
    let data = vec![b'a'; room];
    assert_eq!(
        Chunks::new(0, header, &data, 128).expect("a chunk").total(),
        1
    );
    let data = vec![b'a'; room + 1];
    assert_eq!(
        Chunks::new(0, header, &data, 128).expect("chunks").total(),
        2
    );
}

#[test]
fn a_header_that_fills_the_first_chunk_leaves_the_data_to_the_next() {
    let header = vec![b'h'; 128 - CHUNK_OVERHEAD];
    let chunks: Vec<_> = Chunks::new(1, &header, b"data", 128)
        .expect("chunks")
        .collect();
    assert_eq!(chunks.len(), 2);
    assert_eq!(
        (chunks[0].header.len(), chunks[0].data),
        (header.len(), &b""[..])
    );
    assert_eq!(chunks[1].data, b"data");
}

#[test]
fn chunks_refuse_a_header_too_long_or_more_chunks_than_14_bits_count() {
    let header = vec![b'h'; 128 - CHUNK_OVERHEAD + 1];
    assert_eq!(
        Chunks::new(1, &header, b"", 128).err(),
        Some(ChunkError::Header)
    );
    let header = vec![b'h'; 0x4000];
    assert_eq!(
        Chunks::new(1, &header, b"", u32::MAX).err(),
        Some(ChunkError::Header)
    );
    // 104 bytes a chunk at 128, and 2 fewer in the first beside its header.
    let data = vec![0; 104 * 0x3FFF - 1];
    assert_eq!(
        Chunks::new(1, b"{}", &data, 128).err(),
        Some(ChunkError::Data)
    );
    let data = vec![0; 104 * 0x3FFF - 2];
    assert_eq!(
        Chunks::new(1, b"{}", &data, 128).expect("chunks").total(),
        0x3FFF
    );
    // A largest SysEx of the overhead or less leaves no room for data.
    for max_sysex in [0, 24] {
        assert_eq!(
            Chunks::new(1, b"", b"abc", max_sysex).err(),
            Some(ChunkError::Data)
        );
        assert_eq!(
            Chunks::new(1, b"", b"", max_sysex).map(|chunks| chunks.total()),
            Ok(1)
        );
    }
    assert_eq!(Chunks::new(1, b"", b"abc", 25).expect("chunks").total(), 3);
}

#[test]
fn mcoded7_lays_out_the_common_rules_example() {
    // AAAAaaaa BBBBbbbb CCCCcccc goes out as 0ABC0000, then each byte's low
    // seven bits.
    let mut sent = Vec::new();
    mcoded7::encode(&[0x81, 0x02, 0xC3], &mut sent);
    assert_eq!(sent, [0b0101_0000, 0x01, 0x02, 0x43]);
    let mut sent = Vec::new();
    mcoded7::encode(&[0xFF; 8], &mut sent);
    assert_eq!(
        sent,
        [0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x40, 0x7F]
    );
}

#[test]
fn mcoded7_refuses_bytes_past_7_bits_and_a_group_without_data() {
    assert_eq!(
        mcoded7::decode(&[0x00, 0x80], &mut Vec::new()),
        Err(mcoded7::DecodeError::NotSevenBit)
    );
    assert_eq!(
        mcoded7::decode(&[0x40], &mut Vec::new()),
        Err(mcoded7::DecodeError::Truncated)
    );
    let mut empty = Vec::new();
    assert_eq!(mcoded7::decode(&[], &mut empty), Ok(()));
    assert!(empty.is_empty());
}

proptest! {
    #[test]
    fn mcoded7_round_trips_any_bytes(data in proptest::collection::vec(any::<u8>(), 0..300)) {
        let mut sent = Vec::new();
        mcoded7::encode(&data, &mut sent);
        prop_assert!(sent.is_ascii());
        prop_assert_eq!(sent.len(), mcoded7::encoded_len(data.len()));
        let mut back = Vec::new();
        mcoded7::decode(&sent, &mut back).expect("Mcoded7");
        prop_assert_eq!(back, data);
    }

    #[test]
    fn each_encoding_round_trips(data in proptest::collection::vec(0_u8..0x80, 0..600)) {
        for encoding in [Encoding::Ascii, Encoding::Mcoded7, Encoding::ZlibMcoded7] {
            let sent = encoding.encode(&data);
            prop_assert!(sent.is_ascii());
            prop_assert_eq!(&encoding.decode(&sent, 600).expect("decoded"), &data);
        }
    }
}

#[test]
fn decoding_refuses_what_isn_t_its_encoding_and_data_past_the_cap() {
    assert_eq!(
        Encoding::Ascii.decode(&[0x80], 10),
        Err(DataError::NotSevenBit)
    );
    assert_eq!(
        Encoding::Mcoded7.decode(&[0; 9], 10),
        Err(DataError::Mcoded7)
    );
    let not_zlib = Encoding::Mcoded7.encode(&[0x78, 0x9C, 0xFF, 0xFF]);
    assert_eq!(
        Encoding::ZlibMcoded7.decode(&not_zlib, 10),
        Err(DataError::Zlib)
    );
    // At the cap and one past it, in each encoding.
    let data = [b'x'; 100];
    for encoding in [Encoding::Ascii, Encoding::Mcoded7, Encoding::ZlibMcoded7] {
        let sent = encoding.encode(&data);
        assert_eq!(encoding.decode(&sent, 100).expect("at the cap").len(), 100);
        assert_eq!(
            encoding.decode(&sent, 99),
            Err(DataError::TooLarge),
            "{encoding:?}"
        );
    }
    // A megabyte of zeros in a few hundred bytes.
    let bomb = Encoding::ZlibMcoded7.encode(&vec![0; 1 << 20]);
    assert!(bomb.len() < 2000);
    assert_eq!(
        Encoding::ZlibMcoded7.decode(&bomb, 1 << 16),
        Err(DataError::TooLarge)
    );
}

#[test]
fn encodings_are_named_as_the_common_rules_name_them() {
    for (encoding, name) in [
        (Encoding::Ascii, "ASCII"),
        (Encoding::Mcoded7, "Mcoded7"),
        (Encoding::ZlibMcoded7, "zlib+Mcoded7"),
    ] {
        assert_eq!(encoding.as_str(), name);
        assert_eq!(Encoding::from_name(name), Some(encoding));
    }
    // The common rules' `ResourceList` example spells it MCoded7.
    assert_eq!(Encoding::from_name("MCoded7"), Some(Encoding::Mcoded7));
    assert_eq!(Encoding::from_name("gzip"), None);
}

/// Returns the line that `header` writes.
fn line(header: &Header) -> String {
    let mut bytes = Vec::new();
    header.write(&mut bytes);
    String::from_utf8(bytes).expect("ASCII")
}

#[test]
fn a_header_writes_its_first_property_as_the_common_rules_ask() {
    let mut request = Header::request("ProgramList");
    request.res_id = Some("bank1".into());
    request.offset = Some(10);
    request.limit = Some(5);
    assert_eq!(
        line(&request),
        r#"{"resource":"ProgramList","resId":"bank1","offset":10,"limit":5}"#
    );
    let mut reply = Header::reply(status::OK);
    reply.subscribe_id = Some("sub1".into());
    reply.total_count = Some(128);
    reply.cache_time = Some(30);
    assert_eq!(
        line(&reply),
        r#"{"status":200,"subscribeId":"sub1","totalCount":128,"cacheTime":30}"#
    );
    // A reply that names its resource, as some devices' updates do, still
    // starts with its status.
    let mut named = Header::reply(status::OK);
    named.resource = Some("ChannelList".into());
    assert_eq!(line(&named), r#"{"status":200,"resource":"ChannelList"}"#);
    let mut end = Header::subscription(Command::End);
    end.subscribe_id = Some("sub1".into());
    assert_eq!(line(&end), r#"{"command":"end","subscribeId":"sub1"}"#);
    let mut set = Header::request("X-Patch");
    set.set_partial = true;
    set.flow_control = true;
    set.media_type = Some("application/octet-stream".into());
    assert_eq!(
        line(&set),
        r#"{"resource":"X-Patch","setPartial":true,"flowControl":true,"mediaType":"application/octet-stream"}"#
    );
    assert_eq!(line(&Header::default()), "{}");
}

/// Returns the JSON escape of a UTF-16 unit, `hex` its four lowercase hex
/// digits.
fn escape(hex: &str) -> String {
    let mut escaped = String::from('\\');
    escaped.push('u');
    escaped.push_str(hex);
    escaped
}

#[test]
fn a_header_escapes_what_isn_t_7_bit_ascii_and_reads_back_as_itself() {
    let mut reply = Header::reply(status::NOT_FOUND);
    // The common rules' examples: a note and a word in Japanese. Then a
    // quote, a backslash and a line feed, and a character past the Basic
    // Multilingual Plane, which takes two escapes.
    let characters =
        [0x266A, 0x30CE, 0x30FC, 0x1F3B9].map(|code| char::from_u32(code).expect("a character"));
    let text = format!(
        "Beats{} {}{} \"\\\n {}",
        characters[0], characters[1], characters[2], characters[3]
    );
    reply.message = Some(text);
    let written = line(&reply);
    assert!(written.is_ascii());
    let expected = format!(
        r#"{{"status":404,"message":"Beats{} {}{} \"\\{} {}{}"}}"#,
        escape("266a"),
        escape("30ce"),
        escape("30fc"),
        escape("000a"),
        escape("d83c"),
        escape("dfb9"),
    );
    assert_eq!(written, expected);
    assert_eq!(Header::read(written.as_bytes()), Ok(reply));
}

#[test]
fn reading_a_header_refuses_a_property_of_the_wrong_type() {
    assert_eq!(Header::read(b"{"), Err(HeaderError::Json));
    assert_eq!(Header::read(b"7"), Err(HeaderError::NotObject));
    for (json, key) in [
        (r#"{"status":"200"}"#, "status"),
        (r#"{"status":70000}"#, "status"),
        (r#"{"resource":["a"]}"#, "resource"),
        (r#"{"setPartial":1}"#, "setPartial"),
        (r#"{"offset":-1}"#, "offset"),
        (r#"{"command":"stop"}"#, "command"),
    ] {
        assert_eq!(
            Header::read(json.as_bytes()),
            Err(HeaderError::Field(key)),
            "{json}"
        );
    }
    assert_eq!(
        Header::read(br#"{"mutualEncoding":"gzip"}"#),
        Err(HeaderError::Encoding)
    );
    // Spaces and a manufacturer's own property are read.
    let header =
        Header::read(br#"{ "resource" : "DeviceInfo", "x-mine" : {"a":1} }"#).expect("a header");
    assert_eq!(header, Header::request("DeviceInfo"));
}

#[test]
fn a_reply_carries_only_the_status_codes_that_the_common_rules_define() {
    let defined = [
        200, 201, 341, 342, 343, 400, 403, 404, 405, 406, 407, 413, 415, 445, 500,
    ];
    for code in 0..=999 {
        assert_eq!(status::is_defined(code), defined.contains(&code), "{code}");
    }
    assert!(status::is_success(201) && !status::is_success(341));
}
