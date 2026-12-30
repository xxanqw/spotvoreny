//! A music video is a separate Spotify track. A Canvas or a preview image
//! does not imply the recording has an official video.
use crate::{account::track_id, wire::music_video::VideoAssociations};
use anyhow::{Result, ensure};
use librespot_core::Session;
use librespot_protocol::{
    extended_metadata::{
        BatchedEntityRequest, BatchedExtensionResponse, EntityRequest, ExtensionQuery,
    },
    extension_kind::ExtensionKind,
    metadata::Video,
};
use protobuf::Message;

pub async fn lookup(session: &Session, uri: &str) -> Result<bool> {
    ensure!(track_id(uri).is_some());
    let request = BatchedEntityRequest {
        entity_request: vec![EntityRequest {
            entity_uri: uri.to_owned(),
            query: [
                ExtensionKind::VIDEO_ASSOCIATIONS,
                ExtensionKind::ORIGINAL_VIDEO,
            ]
            .map(|kind| ExtensionQuery {
                extension_kind: kind.into(),
                ..Default::default()
            })
            .into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let response = session.spclient().get_extended_metadata(request).await?;
    Ok(has_video(uri, &response))
}

fn has_video(uri: &str, response: &BatchedExtensionResponse) -> bool {
    response.extended_metadata.iter().any(|group| {
        group.extension_data.iter().any(|row| {
            if row.entity_uri != uri || row.header.status_code != 200 {
                return false;
            }
            let bytes = &row.extension_data.value;
            match group.extension_kind.enum_value() {
                // A video edition can itself be in the user's queue.
                Ok(ExtensionKind::ORIGINAL_VIDEO) => {
                    Video::parse_from_bytes(bytes).is_ok_and(|video| video.gid().len() == 16)
                }
                Ok(ExtensionKind::VIDEO_ASSOCIATIONS) => VideoAssociations::parse_from_bytes(bytes)
                    .is_ok_and(|data| {
                        data.videos
                            .iter()
                            .any(|v| v.uri != uri && track_id(&v.uri).is_some())
                    }),
                _ => false,
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::music_video::MusicVideo;
    use librespot_protocol::{
        entity_extension_data::EntityExtensionData, extended_metadata::EntityExtensionDataArray,
    };

    const SONG: &str = "spotify:track:4PTG3Z6ehGkBFwjybzWkR8";
    const CLIP: &str = "spotify:track:4Bqf9tNvuwvbmG9NPCE8hQ";

    fn group(uri: &str, kind: ExtensionKind, data: impl Message) -> EntityExtensionDataArray {
        let mut row = EntityExtensionData::new();
        row.entity_uri = uri.into();
        row.header.mut_or_insert_default().status_code = 200;
        row.extension_data.mut_or_insert_default().value = data.write_to_bytes().unwrap();
        EntityExtensionDataArray {
            extension_kind: kind.into(),
            extension_data: vec![row],
            ..Default::default()
        }
    }

    #[test]
    fn video_associations_are_scoped_to_the_song_and_validated() {
        let mut data = VideoAssociations::new();
        let mut reply = BatchedExtensionResponse::new();
        for uri in [
            SONG,
            "spotify:episode:4Bqf9tNvuwvbmG9NPCE8hQ",
            "https://example.org",
        ] {
            data.videos.push(MusicVideo {
                uri: uri.into(),
                ..Default::default()
            });
        }
        reply
            .extended_metadata
            .push(group(SONG, ExtensionKind::VIDEO_ASSOCIATIONS, data.clone()));
        assert!(!has_video(SONG, &reply));
        data.videos.push(MusicVideo {
            uri: CLIP.into(),
            ..Default::default()
        });
        reply
            .extended_metadata
            .push(group(SONG, ExtensionKind::VIDEO_ASSOCIATIONS, data));
        assert!(has_video(SONG, &reply));
        assert!(!has_video(CLIP, &reply));
        reply.extended_metadata[1].extension_data[0]
            .header
            .mut_or_insert_default()
            .status_code = 403;
        assert!(!has_video(SONG, &reply));
    }

    #[test]
    fn video_edition_needs_a_valid_video_gid() {
        let mut reply = BatchedExtensionResponse::new();
        reply
            .extended_metadata
            .push(group(CLIP, ExtensionKind::ORIGINAL_VIDEO, Video::new()));
        assert!(!has_video(CLIP, &reply));
        let mut file = Video::new();
        file.set_gid(vec![1; 16]);
        reply
            .extended_metadata
            .push(group(CLIP, ExtensionKind::ORIGINAL_VIDEO, file));
        assert!(has_video(CLIP, &reply));
    }
}
