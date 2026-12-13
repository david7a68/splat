//! A party read belongs to the campaign. The character service also needs an editable
//! character for a write. On an add, omitting the container would give that character the item.
use super::{Bag, Change, Definition, Item, Service};
use crate::{auth::Session, library::natural_key};
use reqwest::{
    Method,
    blocking::{Client, RequestBuilder},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
};

const BASE: &str = "https://character-service.dndbeyond.com/character";
const CAMPAIGN: u64 = 618115330;
const CONTAINER: u64 = 1439493548;
const CUSTOM: u64 = 988229960;
const INVALID: &str = "D&D Beyond returned an incomplete inventory. Refresh to try again.";

#[derive(Deserialize)]
struct Envelope<T> {
    success: bool,
    data: Option<T>,
    pagination: Option<Pagination>,
}

#[derive(Deserialize)]
struct Pagination {
    total: usize,
}

pub(super) struct Live {
    session: Session,
    client: Client,
    campaign: u64,
}

impl Live {
    pub(super) fn new(session: Session, campaign: u64) -> Result<Self, String> {
        Ok(Self {
            session,
            client: crate::party_sync::client().map_err(|e| e.message)?,
            campaign,
        })
    }

    fn send<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<Envelope<T>, String> {
        let response =
            self.session.authorize(request).send().map_err(
                |_| "No reply from D&D Beyond. Check the inventory before trying again.",
            )?;
        match response.status().as_u16() {
            200..=299 => {}
            401 | 403 => {
                return Err(
                    "D&D Beyond denied access. Check your sign-in and campaign permissions.".into(),
                );
            }
            429 => return Err("D&D Beyond is limiting requests. Wait before trying again.".into()),
            _ => return Err("D&D Beyond could not complete the inventory request.".into()),
        }
        // The item list includes complete definitions for every book shared with the campaign.
        const MAX_BYTES: u64 = 64 * 1024 * 1024;
        let mut bytes = Vec::new();
        response
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| INVALID)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("The D&D Beyond reply is too large.".into());
        }
        let reply: Envelope<T> = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        if !reply.success {
            return Err("D&D Beyond rejected the inventory request.".into());
        }
        Ok(reply)
    }

    fn get<T: DeserializeOwned>(&self, path: String) -> Result<T, String> {
        self.send(self.client.get(format!("{BASE}/{path}")))?
            .data
            .ok_or_else(|| INVALID.into())
    }
}

impl Service for Live {
    fn read(&mut self) -> Result<Vec<Item>, String> {
        let data = self.get(format!("v5/party/inventory/{}", self.campaign))?;
        inventory(data, self.campaign)
    }

    fn catalog(&mut self) -> Result<Vec<Definition>, String> {
        catalog(|page| {
            self.send(self.client.get(format!(
                "{BASE}/v5.1/game-data/items?campaignId={}&sharingSetting=2&page={page}&pageSize={PAGE_SIZE}",
                self.campaign
            )))
        })
    }

    fn check_character(&mut self, id: u64) -> Result<(), String> {
        let raw: Value = self.get(format!("v5/character/{id}"))?;
        if number(&raw["id"]) != Some(id)
            || number(&raw["campaign"]["id"]) != Some(self.campaign)
            || raw["canEdit"] != true
        {
            return Err(
                "You need an editable character in this campaign. Refresh the party.".into(),
            );
        }
        Ok(())
    }

    fn write(&mut self, character: u64, change: &Change) -> Result<Vec<u64>, String> {
        let (method, path, body) = mutation(self.campaign, character, change)?;
        let reply = self.send::<Value>(
            self.client
                .request(method, format!("{BASE}/{path}"))
                .json(&body),
        )?;
        let data = reply.data.unwrap_or_default();
        Ok(data["addItems"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| number(&i["id"]))
            .collect())
    }
}

fn number(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| *n != 0)
}

// Decode just the fields we display. Keeping the full catalogue in memory also keeps
// descriptions, action data and modifiers for thousands of items.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: u64,
    entity_type_id: u64,
    name: String,
    can_be_added_to_inventory: Option<bool>,
    bundle_size: Option<u32>,
    is_pack: Option<bool>,
    is_container: Option<bool>,
    filter_type: Option<String>,
    rarity: Option<String>,
    is_legacy: Option<bool>,
    is_homebrew: Option<bool>,
}

impl Entry {
    fn definition(self) -> Definition {
        let detail = [
            self.filter_type.as_deref(),
            self.rarity.as_deref(),
            (self.is_legacy == Some(true)).then_some("Legacy"),
            (self.is_homebrew == Some(true)).then_some("Homebrew"),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        Definition {
            id: self.id,
            kind: self.entity_type_id,
            bundle: self.bundle_size.unwrap_or(1).max(1),
            pack: self.is_pack == Some(true),
            container: self.is_container == Some(true),
            name: self.name,
            detail,
        }
    }
}

const PAGE_SIZE: usize = 1000;

fn catalog(
    mut load: impl FnMut(usize) -> Result<Envelope<Vec<Entry>>, String>,
) -> Result<Vec<Definition>, String> {
    let first = load(0)?;
    let pages = first.pagination.map_or(1, |p| p.total.div_ceil(PAGE_SIZE));
    let mut entries = first.data.ok_or(INVALID)?;
    for page in 1..pages {
        let more = load(page)?.data.ok_or(INVALID)?;
        if more.is_empty() {
            return Err(INVALID.into());
        }
        entries.extend(more);
    }
    let mut definitions = entries
        .into_iter()
        .filter(|e| {
            e.can_be_added_to_inventory == Some(true)
                && e.entity_type_id != CUSTOM
                && e.id > 0
                && e.entity_type_id > 0
                && !e.name.trim().is_empty()
        })
        .map(Entry::definition)
        .collect::<Vec<_>>();
    definitions.sort_by_cached_key(|d| (natural_key(&d.name), d.kind, d.id));
    Ok(definitions)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Inventory {
    party_items: Vec<Value>,
    party_values: Option<Vec<Value>>,
    party_restrictions: Option<Vec<Value>>,
    party_infusions: Option<Vec<Value>>,
}

pub(super) fn inventory(data: Inventory, campaign: u64) -> Result<Vec<Item>, String> {
    let mut values = HashMap::<_, Vec<Value>>::new();
    for value in data.party_values.into_iter().flatten() {
        let key = (number(&value["valueId"]), number(&value["valueTypeId"]));
        values.entry(key).or_default().push(value);
    }
    let mut restricted = HashSet::new();
    for row in data
        .party_restrictions
        .into_iter()
        .chain(data.party_infusions)
        .flatten()
    {
        restricted.insert(number(&row["inventoryMappingId"]).ok_or(INVALID)?);
    }
    // Index once. Names and even definitions can repeat, including two bags of the same kind.
    let mut ids = HashSet::new();
    let mut bag_names = HashMap::<String, usize>::new();
    let mut bags = Vec::new();
    let mut children = HashMap::<u64, Vec<Item>>::new();
    let mut rows = Vec::with_capacity(data.party_items.len());
    for raw in data.party_items {
        let id = number(&raw["id"]).ok_or(INVALID)?;
        let quantity = raw["quantity"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(INVALID)?;
        let entry = serde_json::from_value::<Entry>(raw["definition"].clone()).ok();
        let definition = entry.map(Entry::definition);
        let attributes = values
            .remove(&(Some(id), number(&raw["entityTypeId"])))
            .unwrap_or_default();
        let name = attribute(&attributes, 8)
            .or_else(|| definition.as_ref().map(|d| d.name.as_str()))
            .unwrap_or("Unknown item")
            .to_owned();
        if !ids.insert(id) {
            return Err(INVALID.into());
        }
        let bag = definition.as_ref().is_some_and(|d| d.container);
        let parent = number(&raw["containerEntityId"]).ok_or(INVALID)?;
        let in_bag = match number(&raw["containerEntityTypeId"]) {
            Some(CAMPAIGN) if parent == campaign => false,
            Some(CONTAINER) if !bag => true,
            _ => return Err(INVALID.into()),
        };
        let invalid = quantity == 0
            || definition
                .as_ref()
                .is_none_or(|d| d.id == 0 || d.kind == 0 || d.name.trim().is_empty())
            || (bag && number(&raw["entityTypeId"]) != Some(CONTAINER));
        let in_use =
            restricted.contains(&id) || raw["equipped"] == true || raw["isAttuned"] == true;
        let blocked = if invalid {
            Some("Check this item on D&D Beyond.")
        } else if in_use {
            Some("This item is in use. Release it on D&D Beyond first.")
        } else if !raw["currency"].is_null()
            && raw["currency"]
                .as_object()
                .is_none_or(|coins| coins.values().any(|v| v != 0 && !v.is_null()))
        {
            Some("Move the coins out of this container on D&D Beyond first.")
        } else {
            None
        };
        let charges = raw["limitedUse"]["maxUses"].as_u64().map(|max| {
            let spent = raw["limitedUse"]["numberUsed"].as_u64().unwrap_or_default();
            format!("{} of {max} charges left", max.saturating_sub(spent))
        });
        let detail = [charges.as_deref(), attribute(&attributes, 9)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let item = Item {
            detail,
            id,
            name,
            quantity,
            location: None,
            contents: None,
            // Contents and coins prevent removal but do not prevent adding another item.
            can_store: bag && !invalid && !in_use,
            blocked: blocked.map(str::to_owned),
            definition,
            raw: Value::Array(vec![raw, Value::Array(attributes)]).into(),
        };
        if bag {
            *bag_names.entry(item.name.to_lowercase()).or_default() += 1;
            bags.push(item);
        } else if in_bag {
            children.entry(parent).or_default().push(item);
        } else {
            rows.push(item);
        }
    }
    let order = |item: &Item| (natural_key(&item.name), item.id);
    rows.sort_by_cached_key(order);
    bags.sort_by_cached_key(order);
    for mut bag in bags {
        if bag_names[&bag.name.to_lowercase()] > 1
            || bag.name.eq_ignore_ascii_case("Party inventory")
            || bag.name.eq_ignore_ascii_case("Loose items")
        {
            bag.name = format!("{} #{}", bag.name, bag.id);
        }
        let mut stacks = children.remove(&bag.id).unwrap_or_default();
        bag.contents = Some(stacks.len());
        if !stacks.is_empty() && bag.blocked.is_none() {
            bag.blocked = Some(
                "To remove this container, empty it first. Move items you want to keep on D&D Beyond.".into(),
            );
        }
        for stack in &mut stacks {
            stack.location = Some(Bag {
                id: bag.id,
                name: bag.name.clone(),
            });
        }
        rows.push(bag);
        stacks.sort_by_cached_key(order);
        rows.extend(stacks);
    }
    // A child may arrive before its bag, but never without it.
    if !children.is_empty() {
        return Err(INVALID.into());
    }
    Ok(rows)
}

fn attribute(values: &[Value], kind: u64) -> Option<&str> {
    values.iter().find(|v| v["typeId"] == kind)?["value"]
        .as_str()
        .filter(|s| !s.is_empty())
}

impl Item {
    pub fn can_adjust(&self) -> bool {
        self.blocked.is_none() && self.contents.is_none() && !self.whole_only()
    }

    /// Editing a custom quantity also replaces the notes and description on D&D Beyond.
    pub fn whole_only(&self) -> bool {
        self.definition.as_ref().is_some_and(|d| d.kind == CUSTOM)
    }
}

fn mutation(
    campaign: u64,
    character: u64,
    change: &Change,
) -> Result<(Method, &'static str, Value), String> {
    let (method, path, mut body) = match change {
        Change::Add(d, count, bag) if *count > 0 && d.kind != CUSTOM => {
            let (parent, kind) = match bag {
                None => (campaign, CAMPAIGN),
                Some(bag) if bag.id != 0 && !d.container && !d.pack => (bag.id, CONTAINER),
                Some(_) => return Err("Add containers and packs to the party inventory.".into()),
            };
            (
                Method::POST,
                "v5/inventory/item",
                json!({"equipment":[{
                    "containerEntityId":parent,"containerEntityTypeId":kind,
                    "entityId":d.id,"entityTypeId":d.kind,"quantity":count
                }]}),
            )
        }
        Change::Remove(..) | Change::Set(..) => {
            let (item, remaining) = change
                .stack_target()
                .ok_or("Check the item and quantity before trying again.")?;
            let id = item.id;
            let definition = item.definition.as_ref().ok_or(INVALID)?;
            if item.whole_only() {
                (
                    Method::DELETE,
                    "v5.1/custom/item",
                    json!({"id":definition.id,"mappingId":id,"partyId":campaign}),
                )
            } else if remaining == 0 {
                (
                    Method::DELETE,
                    "v5/inventory/item",
                    json!({"id":id, "removeContainerContents":false}),
                )
            } else {
                (
                    Method::PUT,
                    "v5/inventory/item/quantity",
                    json!({"id":id,"quantity":remaining}),
                )
            }
        }
        _ => return Err("Check the item and quantity before trying again.".into()),
    };
    body["characterId"] = character.into();
    Ok((method, path, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Value {
        json!({
            "partyItems":[
                {"id":71,"entityTypeId":CONTAINER,"quantity":1,"containerEntityId":45,"containerEntityTypeId":CAMPAIGN,
                 "definition":{"id":21,"entityTypeId":35,"name":"Bag","isContainer":true}},
                {"id":72,"entityTypeId":CONTAINER,"quantity":5,"containerEntityId":71,"containerEntityTypeId":CONTAINER,
                 "definition":{"id":22,"entityTypeId":36,"name":"Arrow","canBeAddedToInventory":true,"filterType":"Ammunition"}}
            ],
            "partyValues":[{"valueId":"71","valueTypeId":"1439493548","typeId":8,"value":"Blue bag"}]
        })
    }

    #[test]
    fn a_party_add_targets_the_campaign_and_removal_targets_the_mapping() {
        let data = entries();
        let mut candidates = data["partyItems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["definition"].clone())
            .collect::<Vec<_>>();
        candidates
            .push(json!({"id":23,"entityTypeId":36,"name":"Arrow","canBeAddedToInventory":false}));
        let mut second = candidates.remove(1);
        second["bundleSize"] = json!(20);
        let definitions = catalog(|page| {
            let rows = match page {
                0 => json!(candidates),
                1 => json!([second]),
                _ => panic!("unexpected page"),
            };
            Ok(serde_json::from_value(
                json!({"success": true, "pagination": {"total": 1001}, "data": rows}),
            )
            .unwrap())
        })
        .unwrap();
        assert_eq!(definitions.len(), 1);
        let add = Change::Add(definitions[0].clone(), 3, None);
        assert_eq!(add.pieces(), 60, "three bundles of arrows");
        assert_eq!(
            mutation(45, 63, &add).unwrap(),
            (
                Method::POST,
                "v5/inventory/item",
                json!({
                    "characterId":63, "equipment":[{"entityId":22,"entityTypeId":36,"quantity":3,
                    "containerEntityId":45,"containerEntityTypeId":618115330}]
                })
            )
        );
        let rows = inventory(serde_json::from_value(data).unwrap(), 45).unwrap();
        let bag = Bag {
            id: 71,
            name: "Blue bag".into(),
        };
        assert_eq!(rows[0].contents, Some(1));
        assert_eq!(rows[1].location.as_ref(), Some(&bag));
        assert!(rows[0].blocked.is_some() && rows[0].can_store && !rows[1].can_store);
        let into_bag = |d| mutation(45, 63, &Change::Add(d, 3, Some(bag.clone())));
        assert_eq!(
            into_bag(definitions[0].clone()).unwrap(),
            (
                Method::POST,
                "v5/inventory/item",
                json!({
                    "characterId":63, "equipment":[{"entityId":22,"entityTypeId":36,"quantity":3,
                    "containerEntityId":71,"containerEntityTypeId":1439493548}]
                })
            )
        );
        assert!(into_bag(rows[0].definition.clone().unwrap()).is_err());
        let mut pack = definitions[0].clone();
        pack.pack = true;
        assert!(into_bag(pack).is_err());
        let remove = |n| mutation(45, 63, &Change::Remove(rows[1].clone(), n));
        assert_eq!(
            remove(2).unwrap(),
            (
                Method::PUT,
                "v5/inventory/item/quantity",
                json!({"characterId":63,"id":72,"quantity":3})
            )
        );
        assert_eq!(
            remove(5).unwrap(),
            (
                Method::DELETE,
                "v5/inventory/item",
                json!({"characterId":63,"id":72,"removeContainerContents":false})
            )
        );
        assert!(remove(6).is_err());
        let set = |n| mutation(45, 63, &Change::Set(rows[1].clone(), n));
        assert_eq!(set(3).unwrap(), remove(2).unwrap());
        assert_eq!(
            set(17).unwrap(),
            (
                Method::PUT,
                "v5/inventory/item/quantity",
                json!({"characterId":63,"id":72,"quantity":17})
            )
        );
        assert!(set(0).is_err() && set(5).is_err());
    }

    #[test]
    fn custom_items_are_removed_whole_with_both_ids() {
        let mut data = entries();
        data["partyItems"][1]["definition"]["entityTypeId"] = json!(988229960);
        let rows = inventory(serde_json::from_value(data).unwrap(), 45).unwrap();
        let remove = |n| mutation(45, 63, &Change::Remove(rows[1].clone(), n));
        assert!(!rows[1].can_adjust());
        assert!(mutation(45, 63, &Change::Set(rows[1].clone(), 4)).is_err());
        assert!(remove(1).is_err());
        assert_eq!(
            remove(5).unwrap(),
            (
                Method::DELETE,
                "v5.1/custom/item",
                json!({"characterId":63,"id":22,"mappingId":72,"partyId":45})
            )
        );
    }

    #[test]
    fn invalid_or_restricted_mappings_cannot_be_removed() {
        let mut data = entries();
        let read = |value| inventory(serde_json::from_value(value).unwrap(), 45);
        data["partyRestrictions"] =
            json!([{"inventoryMappingId":72,"itemId":22},{"inventoryMappingId":71,"itemId":21}]);
        let rows = read(data.clone()).unwrap();
        assert!(rows[1].blocked.is_some());
        assert!(!rows[1].can_adjust());
        assert!(!rows[0].can_store);
        data["partyItems"][1]["id"] = json!(71);
        assert!(read(data).is_err());
        assert!(inventory(serde_json::from_value(entries()).unwrap(), 99).is_err());
        let mut dangling = entries();
        dangling["partyItems"][1]["containerEntityId"] = json!(73);
        assert!(read(dangling).is_err());
        let mut unknown = entries();
        unknown["partyItems"][0]["definition"]["isContainer"] = json!(false);
        assert!(read(unknown).is_err());
    }

    #[test]
    fn same_name_bags_keep_their_own_stacks_and_empty_bags_stay_visible() {
        let mut data = entries();
        let mut empty = data["partyItems"][0].clone();
        empty["id"] = json!(73);
        empty["definition"]["name"] = json!("Blue bag");
        let mut coins = empty.clone();
        coins["id"] = json!(74);
        coins["currency"] = json!({"gp":1});
        let mut loose = data["partyItems"][1].clone();
        loose["id"] = json!(75);
        loose["containerEntityId"] = json!(45);
        loose["containerEntityTypeId"] = json!(CAMPAIGN);
        let mappings = data["partyItems"].as_array_mut().unwrap();
        mappings.extend([empty, coins, loose]);
        mappings.reverse();
        let rows = inventory(serde_json::from_value(data).unwrap(), 45).unwrap();
        assert_eq!(
            rows.iter().map(|i| i.id).collect::<Vec<_>>(),
            [75, 71, 72, 73, 74]
        );
        assert_eq!(rows[0].location, None);
        assert_eq!(rows[1].name, "Blue bag #71");
        assert_eq!(rows[2].location.as_ref().unwrap().name, "Blue bag #71");
        assert_eq!(rows[3].name, "Blue bag #73");
        assert_eq!(rows[3].contents, Some(0));
        assert!(rows[3].blocked.is_none() && rows[3].can_store);
        assert!(!rows[3].can_adjust(), "even an empty bag is a container");
        assert!(rows[4].blocked.is_some() && rows[4].can_store);
    }
}
