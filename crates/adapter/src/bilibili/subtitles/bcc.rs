use std::fmt;

use app_core::subtitles::SubtitleFormat;
use media_core::subtitles::{Cue, CueTimingError, TextFormat, render};
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Debug)]
pub enum ExportError {
    ExpectedObject,
    InvalidDocument(serde_json::Error),
    InvalidCue { index: usize, reason: String },
}

impl fmt::Display for ExportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExpectedObject => formatter.write_str("expected a Bilibili subtitle object"),
            Self::InvalidDocument(error) => write!(formatter, "invalid Bilibili subtitle: {error}"),
            Self::InvalidCue { index, reason } => {
                write!(formatter, "invalid subtitle body[{index}]: {reason}")
            }
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidDocument(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Document<'a> {
    #[serde(borrow)]
    body: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
struct BilibiliCue {
    from: f64,
    to: f64,
    content: String,
}

pub(super) fn export_bilibili(json: &str, format: SubtitleFormat) -> Result<String, ExportError> {
    if !json.trim_start().starts_with('{') {
        return Err(ExportError::ExpectedObject);
    }
    let document: Document<'_> =
        serde_json::from_str(json).map_err(ExportError::InvalidDocument)?;
    let text_format = match format {
        SubtitleFormat::WebVtt => Some(TextFormat::WebVtt),
        SubtitleFormat::Srt => Some(TextFormat::Srt),
        SubtitleFormat::Json => None,
    };
    let mut cues = Vec::new();
    for (index, raw) in document.body.into_iter().enumerate() {
        let invalid = |reason| ExportError::InvalidCue { index, reason };
        if !raw.get().starts_with('{') {
            return Err(invalid(
                "expected an object with from, to, and content fields".into(),
            ));
        }
        let cue: BilibiliCue =
            serde_json::from_str(raw.get()).map_err(|error| invalid(error.to_string()))?;
        if text_format.is_some() {
            cues.push(Cue::new(cue.from, cue.to, cue.content).map_err(|error| {
                invalid(
                    match error {
                        CueTimingError::Start => {
                            "from must be a finite, nonnegative time within the millisecond range"
                        }
                        CueTimingError::End => {
                            "to must be a finite, nonnegative time within the millisecond range"
                        }
                        CueTimingError::Order => "to must be greater than from",
                    }
                    .into(),
                )
            })?);
        }
    }
    Ok(match text_format {
        Some(format) => render(cues, format),
        None => json.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_sorted_vtt_with_escaped_multiline_unicode_text() {
        let input = r#"{"body":[
        {"from":2,"to":3,"content":"末尾"},
        {"from":1,"to":2,"content":"第一行\r\n \t\r\n第二行\rA & B < C --> D"},
        {"from":1,"to":3,"content":"同一时间"}
    ]}"#;
        assert_eq!(
            export_bilibili(input, SubtitleFormat::WebVtt).unwrap(),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n第一行\n第二行\nA &amp; B &lt; C --&gt; D\n\n00:00:01.000 --> 00:00:03.000\n同一时间\n\n00:00:02.000 --> 00:00:03.000\n末尾\n\n",
        );
    }

    #[test]
    fn writes_numbered_srt_with_rollover_and_preserves_short_cues() {
        let input = r#"{"body":[
        {"from":59.9996,"to":60.0002,"content":"<实况>\r\n下一行 & 字幕"},
        {"from":1,"to":2,"content":" \r\n\t"},
        {"from":3599.9996,"to":3600.1203,"content":"一小时"}
    ]}"#;
        assert_eq!(
            export_bilibili(input, SubtitleFormat::Srt).unwrap(),
            "1\n00:01:00,000 --> 00:01:00,001\n<实况>\n下一行 & 字幕\n\n2\n01:00:00,000 --> 01:00:00,120\n一小时\n\n",
        );
    }

    #[test]
    fn sorts_by_source_time_and_treats_signed_zero_as_a_tie() {
        let input = r#"{"body":[
        {"from":0.0004,"to":1,"content":"later"},
        {"from":0.0,"to":1,"content":"first"},
        {"from":-0.0,"to":1,"content":"second"}
    ]}"#;
        let output = export_bilibili(input, SubtitleFormat::Srt).unwrap();
        assert!(output.find("first").unwrap() < output.find("second").unwrap());
        assert!(output.find("second").unwrap() < output.find("later").unwrap());
    }

    #[test]
    fn preserves_the_source_json_including_metadata_and_layout() {
        let input = " \n {\"z\": 3, \"body\":[{\"to\":1,\"from\":2,\"content\":\"好\",\"location\":2}],\"a\": true}\n";
        assert_eq!(export_bilibili(input, SubtitleFormat::Json).unwrap(), input);
    }

    #[test]
    fn rejects_invalid_objects_and_reports_original_index_for_bad_cues() {
        for input in ["[]", "[[]]", "{}", r#"{"body":null}"#, r#"{"body":[]"#] {
            assert!(
                export_bilibili(input, SubtitleFormat::Json).is_err(),
                "{input}"
            );
        }
        for cue in [
            r#"[1,2,"text"]"#,
            r#"{"from":"0","to":1,"content":"text"}"#,
            r#"{"from":0,"to":1}"#,
            r#"{"from":0,"to":1e309,"content":"text"}"#,
        ] {
            let input = format!(r#"{{"body":[{{"from":4,"to":5,"content":"text"}},{cue}]}}"#);
            let error = export_bilibili(&input, SubtitleFormat::Json).unwrap_err();
            assert!(
                matches!(error, ExportError::InvalidCue { index: 1, .. }),
                "{error}"
            );
            assert!(error.to_string().contains("body[1]"));
        }
    }

    #[test]
    fn rejects_invalid_timings_in_text_exports() {
        for (from, to, field) in [
            ("-0.0001", "1", "from"),
            ("2", "1", "to"),
            ("2", "2", "to"),
            ("0", "1e309", "number out of range"),
            ("0", "1e300", "to"),
            ("1e300", "2e300", "from"),
        ] {
            let input = format!(
                r#"{{"body":[{{"from":4,"to":5,"content":"text"}},{{"from":{from},"to":{to},"content":"text"}}]}}"#
            );
            for format in [SubtitleFormat::WebVtt, SubtitleFormat::Srt] {
                let error = export_bilibili(&input, format).unwrap_err();
                assert!(
                    matches!(error, ExportError::InvalidCue { index: 1, ref reason } if reason.contains(field)),
                    "{error}"
                );
            }
        }
    }

    #[test]
    fn accepts_empty_body_and_skips_blank_cues() {
        let empty = "{\"body\":[]}";
        let blank = r#"{"body":[{"from":0,"to":1,"content":" \n\t\r"}]}"#;
        for input in [empty, blank] {
            assert_eq!(
                export_bilibili(input, SubtitleFormat::WebVtt).unwrap(),
                "WEBVTT\n\n"
            );
            assert_eq!(export_bilibili(input, SubtitleFormat::Srt).unwrap(), "");
            assert_eq!(export_bilibili(input, SubtitleFormat::Json).unwrap(), input);
        }
    }
}
