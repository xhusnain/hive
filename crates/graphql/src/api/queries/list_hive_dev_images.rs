use hive_graphql_schema::schema;

use crate::error::UserFacingError;

#[derive(cynic::QueryVariables, Debug)]
pub struct ListHiveDevImagesVariables {}

#[derive(cynic::QueryFragment, Debug)]
#[cynic(graphql_type = "RootQuery", variables = "ListHiveDevImagesVariables")]
pub struct ListHiveDevImages {
    #[cynic(rename = "listHiveDevImages")]
    pub list_hive_dev_images: ListHiveDevImagesResult,
}

#[derive(cynic::QueryFragment, Debug, Clone)]
pub struct ListHiveDevImagesOutput {
    pub images: Vec<ImageTag>,
}

#[derive(cynic::QueryFragment, Debug, Clone)]
pub struct ImageTag {
    pub image: String,
    pub repository: String,
    pub tag: String,
}

#[derive(cynic::InlineFragments, Debug)]
pub enum ListHiveDevImagesResult {
    ListHiveDevImagesOutput(ListHiveDevImagesOutput),
    UserFacingError(UserFacingError),
    #[cynic(fallback)]
    Unknown,
}

crate::client::define_operation! {
    ListHiveDevImages(ListHiveDevImagesVariables) -> ListHiveDevImages;
}
