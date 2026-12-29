pub use vmux_ecs::channel::wire::page_location::{
    PageLocationRequest, PageLocationUiState, PageLocationUrl,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_location_preserves_the_document_and_query() {
        let location = PageLocationUiState::try_from(&PageLocationRequest {
            fragment: "appearance".to_string(),
        })
        .unwrap();
        let url = PageLocationUrl::from((&location, "vmux://settings/?section=general#old")).0;
        assert_eq!(url, "vmux://settings/?section=general#appearance");
        assert_eq!(PageLocationUiState::from(url.as_str()), location);
        assert_eq!(
            PageLocationUrl::from((&PageLocationUiState::default(), url.as_str())).0,
            "vmux://settings/?section=general"
        );
    }

    #[test]
    fn location_requests_reject_non_fragment_input() {
        for fragment in ["appearance#other", "appearance\nother", "has space"] {
            assert!(
                PageLocationUiState::try_from(&PageLocationRequest {
                    fragment: fragment.to_string(),
                })
                .is_err()
            );
        }
    }
}
