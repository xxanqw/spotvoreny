//! Spotify's search landing grid and its nested category pages. Browse page
//! handles have a separate namespace from albums, playlists and home sections.
use crate::{
    account::{art, items, valid},
    catalog::{Batch, Catalog, Item, PageData, SectionId},
    discovery::home_item,
    metadata::plain_text,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const ROOT: &str = "spotify:collection:browse";
const SECTION_LIMIT: usize = 20;
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Id([u8; 22]);

impl Id {
    pub fn parse(uri: &str) -> Option<Self> {
        let id = uri.strip_prefix("spotify:page:")?;
        valid(id).then_some(Self(id.as_bytes().try_into().ok()?))
    }
    pub fn uri(self) -> String {
        format!("spotify:page:{}", String::from_utf8_lossy(&self.0))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tile {
    pub id: Id,
    pub name: String,
    pub image: String,
    pub color: u32,
}

#[derive(Clone, Serialize, Deserialize)]
struct Section {
    title: String,
    tiles: Vec<Tile>,
    cards: Vec<Item>,
    id: Option<SectionId>,
    next: Option<usize>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Response {
    title: String,
    color: u32,
    sections: Vec<Section>,
}

#[derive(Default)]
pub struct Page {
    pub data: PageData,
    pub title: String,
    pub color: u32,
    pub rows: Vec<Row>,
    pub scroll: f32,
    pub expanded_shelf: Option<usize>,
}

pub struct Row {
    pub title: String,
    pub tiles: Vec<Tile>,
    pub media: PageData,
}

pub fn query(uri: &str, offset: usize) -> Option<Value> {
    let root = uri == ROOT;
    let (name, hash) = if root {
        (
            "browseAll",
            "dbd8b55e09a58afc52eab438bc228ba28fd72ac2f2148c6c26354980e4579001",
        )
    } else {
        Id::parse(uri)?;
        (
            "browsePage",
            "f5c4e6d668f5716464a231c1cc8b22c1cbf6ad68b09929fd7de813a30581298b",
        )
    };
    let mut vars = json!({
        "pagePagination":{"offset":offset,"limit":10},
        "sectionPagination":{"offset":0,"limit":if root {99} else {SECTION_LIMIT}},
        "browseEndUserIntegration":"INTEGRATION_WEB_PLAYER"
    });
    if !root {
        vars["uri"] = json!(uri);
        vars["includeEpisodeContentRatingsV2"] = json!(false);
    }
    Some(json!({"operationName":name,"variables":vars,
        "extensions":{"persistedQuery":{"version":1,"sha256Hash":hash}}}))
}

pub fn section_query(id: SectionId, offset: usize) -> Value {
    json!({
        "operationName":"browseSection",
        "variables":{
            "uri":id.uri(),
            "pagination":{"offset":offset,"limit":SECTION_LIMIT},
            "browseEndUserIntegration":"INTEGRATION_WEB_PLAYER",
            "includeEpisodeContentRatingsV2":false
        },
        "extensions":{"persistedQuery":{"version":1,
            "sha256Hash":"b13c1cccbfcb6947753c2613411b3566485c21fd5f36d80a80bb64be61ba2d51"}}
    })
}

// The category response only has totalCount. Subsequent section responses
// include a cursor, where an explicit null means the end of the list.
pub(crate) fn section_next(page: &Value, offset: usize) -> Option<usize> {
    let count = page["items"].as_array()?.len();
    if let Some(next) = page["pagingInfo"].get("nextOffset") {
        return usize::try_from(next.as_u64()?).ok().filter(|&n| n > offset);
    }
    // Count raw slots, including unsupported or duplicate cards.
    let end = offset.checked_add(count)?;
    (count > 0 && page["totalCount"].as_u64()? > end as u64).then_some(end)
}

pub fn parse_section(body: &Value, offset: usize) -> Result<Batch> {
    let section = &body["data"]["browseSection"];
    ensure!(
        section["__typename"] == "BrowseSection",
        "missing browse section"
    );
    section_items(&section["sectionItems"], offset)
}

pub(crate) fn section_items(page: &Value, offset: usize) -> Result<Batch> {
    let rows = page["items"].as_array().context("missing section items")?;
    let mut batch = Batch {
        next: section_next(page, offset),
        ..Default::default()
    };
    for row in rows {
        if let Some(item) = home_item(row, &mut batch)
            && !batch.items.iter().any(|i| i.uri == item.uri)
        {
            batch.items.push(item);
        }
    }
    Ok(batch)
}

fn title(obj: &Value) -> String {
    obj["title"]["transformedLabel"]
        .as_str()
        .map(plain_text)
        .unwrap_or_default()
}

fn color(v: &Value) -> u32 {
    v["hex"]
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or(0x304966)
}

fn tile(row: &Value) -> Option<Tile> {
    let id = Id::parse(row["uri"].as_str()?)?;
    let card = &row["content"]["data"]["data"]["cardRepresentation"];
    let name = title(card);
    (!name.is_empty()).then(|| Tile {
        id,
        name,
        image: art(&card["artwork"]["sources"]),
        color: color(&card["backgroundColor"]),
    })
}

pub fn parse(body: &Value, offset: usize) -> Result<Batch> {
    let page = body["data"]
        .get("browseStart")
        .unwrap_or(&body["data"]["browse"]);
    let sections = &page["sections"];
    let rows = sections["items"]
        .as_array()
        .context("missing browse sections")?;
    let mut batch = Batch::default();
    let mut result = Response {
        title: title(&page["header"]),
        color: color(&page["header"]["color"]),
        sections: vec![],
    };
    for row in rows {
        let page = &row["sectionItems"];
        let id = row["uri"].as_str().and_then(SectionId::parse);
        let mut section = Section {
            title: title(&row["data"]),
            tiles: vec![],
            cards: vec![],
            id,
            next: id.and_then(|_| section_next(page, 0)),
        };
        for item in items(&page["items"]) {
            if let Some(tile) = tile(item) {
                section.tiles.push(tile);
            } else if let Some(card) = home_item(item, &mut batch) {
                section.cards.push(card);
            }
        }
        if !section.tiles.is_empty() || !section.cards.is_empty() {
            result.sections.push(section);
        }
    }
    batch.next = sections["pagingInfo"]["nextOffset"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&v| v > offset && !rows.is_empty());
    batch.browse = Some(result);
    Ok(batch)
}

impl Catalog {
    pub fn apply_browse(&mut self, id: Option<Id>, offset: usize, mut batch: Batch) {
        let page = self.browse.entry(id).or_default();
        let Some(result) = batch.browse else {
            page.data.error = Some(crate::catalog::LoadError::Unavailable);
            return;
        };
        if offset == 0 {
            page.rows.clear();
            page.title = result.title;
            page.color = result.color;
        }
        page.data = PageData {
            loaded: true,
            next: batch.next,
            ..Default::default()
        };
        for section in result.sections {
            let mut ids = Vec::new();
            for card in section.cards.into_iter().filter(Item::navigable) {
                let release = batch.releases.remove(&card.uri);
                let n = self.add(card);
                if let Some(release) = release {
                    self.entries[n]
                        .details
                        .release
                        .get_or_insert_with(|| Box::new(release));
                }
                if !ids.contains(&n) {
                    ids.push(n);
                }
            }
            self.browse.get_mut(&id).unwrap().rows.push(Row {
                title: section.title,
                tiles: section.tiles,
                media: PageData {
                    ids,
                    loaded: true,
                    section_id: section.id,
                    next: section.next,
                    ..Default::default()
                },
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ROOT, parse, query};
    use crate::{Page, Player, Spot, Target, i18n};
    use gpui::{Modifiers, TestAppContext, px, size};
    use serde_json::json;

    const MUSIC: &str = "spotify:page:0JQ5DAqbMKFSi39LMRT0Cy";

    #[test]
    fn section_cursor_advances_over_gaps_and_stops_at_the_end() {
        let mut page = json!({"totalCount":90, "items":[], "pagingInfo":{"nextOffset":40}});
        assert_eq!(super::section_next(&page, 20), Some(40));
        assert_eq!(super::section_next(&page, 40), None);
        assert_eq!(super::section_next(&page, 60), None);
        page["items"] = json!([{}, {}]);
        page["pagingInfo"]["nextOffset"] = json!(null);
        assert_eq!(super::section_next(&page, 40), None);
        page["pagingInfo"] = json!({});
        assert_eq!(super::section_next(&page, 40), Some(42));
    }

    #[gpui::test]
    fn browse_grid_links_to_real_shelves_and_back(cx: &mut TestAppContext) {
        let response = json!({"data":{"browseStart":{"sections":{"items":[{
            "data":{"title":{"transformedLabel":"Browse all"}},
            "sectionItems":{"items":[
                {"uri":"spotify:page:bad"},
                {"uri":MUSIC,"content":{"data":{"data":{"cardRepresentation":{
                    "title":{"transformedLabel":"Music"},"backgroundColor":{"hex":"#dc148c"}
                }}}}}
            ]}
        }]}}}});
        let language = i18n::current();
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.catalog.apply(
                Target::Browse(None, language),
                0,
                parse(&response, 0).unwrap(),
                vec![],
            );
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        for selector in ["browse", "browse-category-0"] {
            let pos = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        }
        let Page::Browse(Some(id)) = spot.read_with(cx, |s, _| s.page) else {
            panic!()
        };
        assert_eq!(id.uri(), MUSIC);
        assert!(query("spotify:page:wrong", 0).is_none());
        assert_eq!(query(ROOT, 0).unwrap()["operationName"], "browseAll");
        assert_eq!(
            query(MUSIC, 10).unwrap()["variables"]["pagePagination"]["offset"],
            10
        );
        let detail = json!({"data":{"browse":{
            "header":{"title":{"transformedLabel":"Music"}},
            "sections":{"pagingInfo":{"nextOffset":10},"items":[{
                "data":{"title":{"transformedLabel":"New"}},
                "sectionItems":{"items":[{"content":{"data":{
                    "uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M", "name":"Today"
                }}}]}
            }]}
        }}});
        spot.update(cx, |s, cx| {
            let c = &mut s.player.catalog;
            let target = Target::Browse(Some(id), language);
            c.apply(target, 0, parse(&detail, 0).unwrap(), vec![]);
            assert_eq!(c.data(target).next, Some(10));
            assert_eq!(parse(&detail, 10).unwrap().next, None);
            assert_eq!(c.browse[&None].rows[0].tiles[0].color, 0xdc148c);
            cx.notify();
        });
        cx.run_until_parked();
        let card = cx.debug_bounds("card-10-0").unwrap();
        cx.simulate_click(card.center(), Modifiers::default());
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            assert!(matches!(s.page, Page::Media(_)));
            s.travel(false, cx);
            assert_eq!(s.page, Page::Browse(Some(id)));
            s.travel(false, cx);
            assert_eq!(s.page, Page::Browse(None));
        });
    }
}
