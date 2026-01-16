use std::{borrow::Cow, cmp, collections::HashMap, env, time::Duration};
use dotenv::dotenv;
use reqwest::{Client, header::{self, HeaderMap}};
use tokio::{task, time};

#[derive(PartialEq, Debug)]
enum OnlineState {
    Unknown,
    Online,
    Offline,
}

struct PicartoClient {
    base_client: Client
}

#[derive(serde::Deserialize)]
struct ChannelStatus {
    #[serde(default)]
    title: String,
    online: bool,
}

impl PicartoClient {
    const BASE_URL: &str = "https://api.picarto.tv/api/v1";

    pub fn new() -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(header::USER_AGENT, header::HeaderValue::from_static("Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:146.0) Gecko/20100101 Firefox/146.0"));

        let client = Client::builder()
            .default_headers(headers)
            .build()
            .expect("Failed to create from builder");
        
        PicartoClient { 
            base_client: client
        }
    }

    async fn request_channel_status(&self, channel_name: &str) -> Result<ChannelStatus, Box<dyn std::error::Error>> {
        let endpoint = format!("{}/channel/name/{channel_name}", Self::BASE_URL);

        let response = self.base_client.get(endpoint)
            .send()
            .await?;
        
        let status  = response.json::<ChannelStatus>().await?;
        Ok(status)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    dotenv().ok();

    let forever = task::spawn(async {
        let channel= env::var("CHANNEL").expect("missing CHANNEL environment variable.");
        let channel_link = format!("https://picarto.tv/{channel}");
        let client = PicartoClient::new();

        let interval_duration = env::var("INTERVAL")
            .unwrap_or(String::from("5"))
            .parse()
            .expect("cannot parse INTERVAL");

        let interval_duration = Duration::from_mins(cmp::max(interval_duration, 1) );

        let mut interval = time::interval(interval_duration);
        let mut previous_state = OnlineState::Unknown;

        let mut register = handlebars::Handlebars::new();
        let template_string = env::var("LIVE_MESSAGE").unwrap_or(String::from("{{channel}} went live!\n{{channel_link}}"));
        register.register_template_string("websocket_message", template_string).expect("Failed making template");

        let mut mapping = HashMap::<&str, Cow<str>>::new();

        mapping.insert("channel", Cow::Borrowed(&channel));
        mapping.insert("channel_link", Cow::Borrowed(&channel_link));

        loop {
            interval.tick().await;
            let status = match client.request_channel_status(&channel).await {
                Ok(status) => status,
                Err(e) => {
                    println!("Failed to fetch channel status: {e}");
                    continue;
                }
            };

            let new_online_state = if status.online { OnlineState::Online} else { OnlineState::Offline };

            if new_online_state != previous_state {
                println!("state changed {previous_state:?} -> {new_online_state:?}");

                if new_online_state == OnlineState::Online {
                    mapping.insert("title", Cow::Owned(status.title));

                    let formatted_message = register.render("websocket_message", &mapping).expect("Formatting failed");

                    let notification_result = send_live_notification(&formatted_message).await;
                    if notification_result.is_err() {
                        println!("{}", notification_result.unwrap_err());
                    }
                }

                previous_state = new_online_state
            }
        }
    });

    let _ = forever.await;
}

async fn send_live_notification(message: &str) -> Result<(), Box<dyn std::error::Error>> {
    let webhook_url = env::var("WEBHOOK_URL")?;

    let http = serenity::http::Http::new("");
    let webhook = serenity::model::webhook::Webhook::from_url(&http, &webhook_url)
        .await?;

    let builder = serenity::builder::ExecuteWebhook::new()
        .content(message);

    webhook.execute(&http, false, builder).await?;
    Ok(())
}
