//! Page conversion is confined to the open sidecar JSON boundary.
pub mod sidecar {
    use pdfx_contracts::{ErrorCode, PageIndex};

    pub fn import_page(page: u32, page_count: u32) -> Result<PageIndex, ErrorCode> {
        PageIndex::new(page.checked_sub(1).ok_or(ErrorCode::BadInput)?, page_count)
    }

    pub fn export_page(index: PageIndex) -> u32 {
        // A valid PageIndex is strictly smaller than its u32 page count.
        index.get() + 1
    }

    #[test]
    fn only_one_based_pages_round_trip() {
        for count in [1, 2, u32::MAX] {
            for page in [1, count] {
                let index = import_page(page, count).unwrap();
                assert_eq!(index.get(), page - 1);
                assert_eq!(export_page(index), page);
            }
        }
        assert!(import_page(0, 10).is_err());
        assert!(import_page(1, 0).is_err());
        assert!(import_page(11, 10).is_err());
    }
}
