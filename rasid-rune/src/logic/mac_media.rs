pub fn parse_now_playing(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .filter_map(|line| {
            let (id, title) = line.trim_end_matches(['\r', '\n']).split_once('\t')?;
            let (id, title) = (id.trim(), title.trim());
            (!id.is_empty() && !title.is_empty()).then(|| (id.to_string(), title.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_one_line() {
        assert_eq!(
            parse_now_playing("com.apple.Music\tSong A\n"),
            vec![("com.apple.Music".into(), "Song A".into())]
        );
    }

    #[test]
    fn parses_crlf_and_multiple_lines() {
        assert_eq!(
            parse_now_playing("com.apple.Music\tSong A\r\ncom.spotify.client\tTrack B"),
            vec![
                ("com.apple.Music".into(), "Song A".into()),
                ("com.spotify.client".into(), "Track B".into())
            ]
        );
    }

    #[test]
    fn skips_malformed_and_empty_lines() {
        assert!(parse_now_playing("").is_empty());
        assert!(parse_now_playing("junk\n\t\ncom.apple.Music\t\n ").is_empty());
        assert_eq!(
            parse_now_playing("  \n com.spotify.client \t Track C \n"),
            vec![("com.spotify.client".into(), "Track C".into())]
        );
    }
}
