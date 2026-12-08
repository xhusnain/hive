use cloud_objects::cloud_object::CloudObjectMetadata;
use hive_core::ui::appearance::Appearance;
use hive_core::ui::theme::Fill;
use hiveui::Element;
use hiveui::elements::MouseStateHandle;

use super::{HiveDriveItem, HiveDriveItemId};
use crate::cloud_object::Space;
use crate::drive::DriveObjectType;
use crate::drive::index::DriveIndexAction;

#[derive(Clone)]
pub struct HiveDriveSpace {
    space: Space,
}

impl HiveDriveSpace {
    #[allow(dead_code)]
    pub fn new(space: Space) -> Self {
        Self { space }
    }
}

impl HiveDriveItem for HiveDriveSpace {
    fn display_name(&self) -> Option<String> {
        None
    }

    fn metadata(&self) -> Option<&CloudObjectMetadata> {
        None
    }

    fn object_type(&self) -> Option<DriveObjectType> {
        None
    }

    fn secondary_icon(&self, _color: Option<Fill>) -> Option<Box<dyn Element>> {
        None
    }

    fn click_action(&self) -> Option<DriveIndexAction> {
        None
    }

    fn preview(&self, _appearance: &Appearance) -> Option<Box<dyn Element>> {
        None
    }

    fn hive_drive_id(&self) -> HiveDriveItemId {
        HiveDriveItemId::Space(self.space)
    }

    fn sync_status_icon(
        &self,
        _sync_queue_is_dequeueing: bool,
        _hover_state: MouseStateHandle,
        _appearance: &Appearance,
    ) -> Option<Box<dyn Element>> {
        None
    }

    fn clone_box(&self) -> Box<dyn HiveDriveItem> {
        Box::new(self.clone())
    }

    fn action_summary(&self, _app: &hiveui::AppContext) -> Option<String> {
        None
    }
}
