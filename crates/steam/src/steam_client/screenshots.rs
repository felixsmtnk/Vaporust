//! Screenshots in Steam Cloud.

use super::*;
use steam_vent_proto::steammessages_publishedfile_steamclient::CPublishedFile_GetUserFiles_Request;

#[derive(Debug, Clone)]
pub struct CloudScreenshot {
    pub id: u64,
    pub appid: u32,
    pub app_name: String,
    pub caption: String,
    pub file_url: String,
    pub preview_url: String,
    pub time: u32,
    /// 0 everyone, 1 friends, 2 only me, 3 unlisted.
    pub visibility: u32,
    pub votes_up: u32,
    pub comments: u32,
}

impl SteamClient {
    /// A page (from 1) of someone's screenshots, the newest first, and how many there are in all.
    /// App 0 means every game.
    pub async fn user_screenshots(&self, steam_id: u64, app: u32, page: u32, per_page: u32) -> Result<(u32, Vec<CloudScreenshot>)> {
        let mut request = CPublishedFile_GetUserFiles_Request::new();
        request.set_steamid(steam_id);
        request.set_appid(app);
        request.set_page(page.max(1));
        request.set_numperpage(per_page);
        request.set_type("myfiles".into());
        // EPublishedFileInfoMatchingFileType: screenshots.
        request.set_filetype(4);
        request.set_sortmethod("newestfirst".into());
        request.set_return_short_description(true);
        request.set_return_vote_data(true);
        let answer = self.require_connection()?.service_method(request).await.context("Steam did not show the screenshots")?;
        let shot = |d: &steam_vent_proto::steammessages_publishedfile_steamclient::PublishedFileDetails| CloudScreenshot {
            id: d.publishedfileid(),
            appid: d.consumer_appid(),
            app_name: d.app_name().to_string(),
            caption: if d.title().is_empty() { d.short_description() } else { d.title() }.to_string(),
            file_url: d.file_url().to_string(),
            preview_url: d.preview_url().to_string(),
            time: d.time_created(),
            visibility: d.visibility(),
            votes_up: d.vote_data.get_or_default().votes_up(),
            comments: d.num_comments_public().max(0) as u32,
        };
        Ok((answer.total(), answer.publishedfiledetails.iter().map(shot).collect()))
    }
}
