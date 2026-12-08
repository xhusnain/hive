// Our class for handling NSServices messages.
@interface HiveServicesProvider : NSObject
@end

// Functions implemented in Rust.
id hive_services_provider_custom_url_scheme();
void hive_app_open_urls(id app, id urls);
