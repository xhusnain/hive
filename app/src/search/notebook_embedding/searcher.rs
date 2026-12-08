use cloud_objects::ids::SyncId;
use hive_search_core::mixer::SearchMixer;

pub type EmbeddingSearchMixer = SearchMixer<EmbeddingSearchItemAction>;

#[derive(Clone, Debug)]
pub enum EmbeddingSearchItemAction {
    AcceptWorkflow(SyncId),
    AcceptNotebook(SyncId),
}
