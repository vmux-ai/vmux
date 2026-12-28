use crate::browser_process::custom_scheme::SchemeResponse;

#[derive(Clone, Default, Debug)]
pub struct HeadersResponser {
    pub mime_type: String,
    pub status_code: u32,
    pub headers: Vec<(String, String)>,
    pub response_length: usize,
}

impl HeadersResponser {
    pub fn prepare(
        &mut self,
        cef_response: &SchemeResponse,
        range: &Option<(usize, Option<usize>)>,
    ) {
        self.mime_type = cef_response.mime_type.clone();
        let valid_range = effective_range(cef_response.status_code, cef_response.data.len(), range);
        self.status_code = if valid_range.is_some() {
            206
        } else {
            cef_response.status_code
        };
        self.headers.clear();
        self.response_length = match valid_range {
            Some((start, end)) => end.saturating_sub(start),
            None => cef_response.data.len(),
        };
        self.headers
            .push(("Access-Control-Allow-Origin".to_string(), "*".to_string()));
        self.headers
            .push(("Access-Control-Allow-Methods".to_string(), "*".to_string()));
        self.headers
            .push(("Access-Control-Allow-Headers".to_string(), "*".to_string()));
        if let Some((start, end)) = valid_range {
            self.headers.push((
                "Content-Range".to_string(),
                format!("bytes {start}-{end}/{}", cef_response.data.len()),
            ));
            self.headers
                .push(("Accept-Ranges".to_string(), "bytes".to_string()));
        }
    }
}

pub(crate) fn effective_range(
    status_code: u32,
    data_len: usize,
    range: &Option<(usize, Option<usize>)>,
) -> Option<(usize, usize)> {
    if status_code != 200 {
        return None;
    }
    let (start, end) = (*range)?;
    if start > data_len {
        return None;
    }
    let clamped_end = end.unwrap_or(data_len).min(data_len);
    if start > clamped_end {
        return None;
    }
    Some((start, clamped_end))
}

#[cfg(test)]
fn content_range_header_value(
    data: &[u8],
    range: &Option<(usize, Option<usize>)>,
) -> Option<String> {
    let (start, end) = effective_range(200, data.len(), range)?;
    Some(format!("bytes {}-{}/{}", start, end, data.len()))
}

#[cfg(test)]
fn obtain_response_length(data: &[u8], range: &Option<(usize, Option<usize>)>) -> usize {
    match effective_range(200, data.len(), range) {
        Some((start, end)) => end.saturating_sub(start),
        None => data.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_obtain_response_length_no_range() {
        let data = b"Hello, World!";
        assert_eq!(obtain_response_length(data, &None), 13);
    }

    #[test]
    fn test_obtain_response_length_empty_data_no_range() {
        assert_eq!(obtain_response_length(b"", &None), 0);
    }

    #[test]
    fn test_obtain_response_length_range_with_end() {
        assert_eq!(
            obtain_response_length(b"Hello, World!", &Some((0, Some(5)))),
            5
        );
    }

    #[test]
    fn test_obtain_response_length_range_partial() {
        assert_eq!(
            obtain_response_length(b"Hello, World!", &Some((7, Some(12)))),
            5
        );
    }

    #[test]
    fn test_obtain_response_length_range_without_end() {
        assert_eq!(
            obtain_response_length(b"Hello, World!", &Some((7, None))),
            6
        );
    }

    #[test]
    fn test_obtain_response_length_range_from_start() {
        assert_eq!(
            obtain_response_length(b"Hello, World!", &Some((0, None))),
            13
        );
    }

    #[test]
    fn test_obtain_response_length_range_zero_length() {
        assert_eq!(
            obtain_response_length(b"Hello, World!", &Some((5, Some(5)))),
            0
        );
    }

    #[test]
    fn test_obtain_response_length_range_end_equals_data_len() {
        assert_eq!(
            obtain_response_length(b"Hello, World!", &Some((0, Some(13)))),
            13
        );
    }

    #[test]
    fn test_obtain_response_length_empty_data_with_range() {
        assert_eq!(obtain_response_length(b"", &Some((0, None))), 0);
    }

    #[test]
    fn test_obtain_response_length_large_data() {
        let data = vec![0u8; 1024];
        assert_eq!(obtain_response_length(&data, &None), 1024);
    }

    #[test]
    fn test_obtain_response_length_large_data_with_range() {
        let data = vec![0u8; 1024];
        assert_eq!(obtain_response_length(&data, &Some((100, Some(200)))), 100);
    }

    #[test]
    fn test_content_range_header_value_no_range() {
        assert_eq!(content_range_header_value(b"Hello, World!", &None), None);
    }

    #[test]
    fn test_content_range_header_value_range_with_end() {
        assert_eq!(
            content_range_header_value(b"Hello, World!", &Some((0, Some(5)))),
            Some("bytes 0-5/13".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_range_without_end() {
        assert_eq!(
            content_range_header_value(b"Hello, World!", &Some((7, None))),
            Some("bytes 7-13/13".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_range_from_start() {
        assert_eq!(
            content_range_header_value(b"Hello, World!", &Some((0, None))),
            Some("bytes 0-13/13".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_range_partial() {
        assert_eq!(
            content_range_header_value(b"Hello, World!", &Some((7, Some(12)))),
            Some("bytes 7-12/13".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_range_single_byte() {
        assert_eq!(
            content_range_header_value(b"Hello, World!", &Some((5, Some(6)))),
            Some("bytes 5-6/13".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_range_last_byte() {
        assert_eq!(
            content_range_header_value(b"Hello, World!", &Some((12, Some(13)))),
            Some("bytes 12-13/13".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_single_byte_data() {
        assert_eq!(
            content_range_header_value(b"a", &Some((0, None))),
            Some("bytes 0-1/1".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_large_data() {
        let data = vec![0u8; 1024];
        assert_eq!(
            content_range_header_value(&data, &Some((100, Some(200)))),
            Some("bytes 100-200/1024".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_large_data_no_end() {
        let data = vec![0u8; 1024];
        assert_eq!(
            content_range_header_value(&data, &Some((500, None))),
            Some("bytes 500-1024/1024".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_zero_start() {
        assert_eq!(
            content_range_header_value(b"test", &Some((0, Some(2)))),
            Some("bytes 0-2/4".to_string())
        );
    }

    #[test]
    fn test_content_range_header_value_range_end_equals_data_len() {
        assert_eq!(
            content_range_header_value(b"Hello, World!", &Some((0, Some(13)))),
            Some("bytes 0-13/13".to_string())
        );
    }

    #[test]
    fn status_code_is_206_for_partial_content() {
        let mut headers_responser = HeadersResponser::default();
        headers_responser.prepare(
            &SchemeResponse {
                status_code: 200,
                data: b"Hello, World!".to_vec(),
                ..Default::default()
            },
            &Some((0, Some(5))),
        );
        assert_eq!(headers_responser.status_code, 206);
    }

    #[test]
    fn status_code_404_is_not_rewritten_to_206_for_range_request() {
        let mut headers_responser = HeadersResponser::default();
        let not_found = SchemeResponse::default();
        headers_responser.prepare(&not_found, &Some((0, Some(5))));
        assert_eq!(headers_responser.status_code, 404);
        assert_eq!(headers_responser.response_length, not_found.data.len());
        assert!(
            !headers_responser
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("Content-Range"))
        );
    }

    #[test]
    fn inverted_or_out_of_bounds_ranges_do_not_underflow() {
        let mut headers_responser = HeadersResponser::default();
        let ok = SchemeResponse {
            status_code: 200,
            data: b"Hello, World!".to_vec(),
            ..Default::default()
        };
        headers_responser.prepare(&ok, &Some((100, Some(50))));
        assert_eq!(headers_responser.status_code, 200);
        assert_eq!(headers_responser.response_length, ok.data.len());

        headers_responser.prepare(&ok, &Some((1000, None)));
        assert_eq!(headers_responser.status_code, 200);
        assert_eq!(headers_responser.response_length, ok.data.len());
    }
}
