//! The adapter's own code, asked against the Jellyfin a probe runs.

use std::sync::Arc;

use jellyfin_adapter::credential::{Credential, Holding};
use jellyfin_adapter::jellyfin::Jellyfin;
use lemonfiber_ports::service::{FiledAt, Furnishing as _};

#[tokio::test]
#[ignore = "asks a server a probe runs"]
async fn furnishes() {
    let held: Arc<dyn Holding> = Arc::new(Credential {
        username: "owner".to_owned(),
        password: "a-word-of-the-owner-0".to_owned(),
    });
    let web = Arc::new(lemonfiber_adapter_kit::web::Web::new().unwrap());
    let jellyfin = Jellyfin::new(web, "http://127.0.0.1:18096", held);
    let filed = [("movies", "movies"), ("tv", "tv")].map(|(media_type, folder)| FiledAt {
        media_type: media_type.to_owned(),
        folder: format!("/data/media/{folder}"),
    });
    for nth in 0..3 {
        let began = std::time::Instant::now();
        let answered = jellyfin.furnish(&filed).await;
        println!("SEEN furnish {nth}: {answered:?} in {:.1?}", began.elapsed());
    }
}
