use cloud_object_models::CloudMCPServer;
use cloud_objects::cloud_object::CloudObjectMetadata;
use cloud_objects::drive::CloudObjectTypeAndId;
use hive_core::ui::appearance::Appearance;
use hive_core::ui::theme::Fill;
use hiveui::elements::MouseStateHandle;
use hiveui::{AppContext, Element};

use super::{HiveDriveItem, HiveDriveItemId};
use crate::drive::DriveObjectType;
use crate::drive::index::DriveIndexAction;

#[derive(Clone)]
pub struct HiveDriveMCPServer {
    id: CloudObjectTypeAndId,
    mcp_server: CloudMCPServer,
}

impl HiveDriveMCPServer {
    pub fn new(id: CloudObjectTypeAndId, mcp_server: CloudMCPServer) -> Self {
        Self { id, mcp_server }
    }
}

impl HiveDriveItem for HiveDriveMCPServer {
    fn display_name(&self) -> Option<String> {
        Some(self.mcp_server.model().string_model.name.clone())
    }
    fn metadata(&self) -> Option<&CloudObjectMetadata> {
        Some(&self.mcp_server.metadata)
    }

    fn object_type(&self) -> Option<DriveObjectType> {
        Some(DriveObjectType::MCPServer)
    }

    fn secondary_icon(&self, _color: Option<Fill>) -> Option<Box<dyn Element>> {
        None
    }

    fn click_action(&self) -> Option<DriveIndexAction> {
        Some(DriveIndexAction::OpenMCPServerCollection)
    }

    fn preview(&self, _appearance: &Appearance) -> Option<Box<dyn Element>> {
        // TODO
        None
    }

    fn hive_drive_id(&self) -> HiveDriveItemId {
        HiveDriveItemId::Object(self.id)
    }

    fn sync_status_icon(
        &self,
        sync_queue_is_dequeueing: bool,
        hover_state: MouseStateHandle,
        appearance: &Appearance,
    ) -> Option<Box<dyn Element>> {
        self.mcp_server
            .metadata
            .pending_changes_statuses
            .render_icon(sync_queue_is_dequeueing, hover_state, appearance)
    }

    fn action_summary(&self, _app: &AppContext) -> Option<String> {
        None
    }

    fn clone_box(&self) -> Box<dyn HiveDriveItem> {
        Box::new(self.clone())
    }
}
