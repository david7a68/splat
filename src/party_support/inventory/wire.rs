//! The character service's routes for a campaign's inventory. An add without a container would
//! give the item to the character that the write needs.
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
const PAGE_SIZE: usize = 1000;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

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
        let reply = self.session.authorize(request)?.send();
        let reply = reply
            .map_err(|_| "No reply from D&D Beyond. Check the inventory before trying again.")?;
        let refused = match reply.status().as_u16() {
            200..=299 => None,
            401 | 403 => {
                Some("D&D Beyond denied access. Check your sign-in and campaign permissions.")
            }
            429 => Some("D&D Beyond is limiting requests. Wait before trying again."),
            _ => Some("D&D Beyond could not complete the inventory request."),
        };
        if let Some(refused) = refused {
            return Err(refused.into());
        }
        let envelope: Envelope<T> =
            serde_json::from_reader(std::io::BufReader::new(reply.take(MAX_BYTES)))
                .map_err(|_| INVALID)?;
        if !envelope.success {
            return Err("D&D Beyond rejected the inventory request.".into());
        }
        Ok(envelope)
    }

    fn get<T: DeserializeOwned>(&self, path: String) -> Result<Envelope<T>, String> {
        self.send(self.client.get(format!("{BASE}/{path}")))
    }
}

impl Service for Live {
    fn read(&mut self) -> Result<Vec<Item>, String> {
        let reply = self.get(format!("v5/party/inventory/{}", self.campaign))?;
        inventory(reply.data.ok_or(INVALID)?, self.campaign)
    }

    fn catalog(&mut self) -> Result<Vec<Definition>, String> {
        let campaign = self.campaign;
        catalog(|page| {
            self.get(format!(
                "v5.1/game-data/items?campaignId={campaign}&sharingSetting=2&page={page}&pageSize={PAGE_SIZE}"
            ))
        })
    }

    fn check_character(&mut self, id: u64) -> Result<(), String> {
        let raw: Value = self
            .get(format!("v5/character/{id}"))?
            .data
            .ok_or(INVALID)?;
        let ours = number(&raw["id"]) == Some(id)
            && number(&raw["campaign"]["id"]) == Some(self.campaign)
            && raw["canEdit"] == true;
        let refused = "You need an editable character in this campaign. Refresh the party.";
        ours.then_some(()).ok_or_else(|| refused.into())
    }

    fn write(&mut self, character: u64, change: &Change) -> Result<Vec<u64>, String> {
        let (method, path, body) = mutation(self.campaign, character, change)?;
        let request = self.client.request(method, format!("{BASE}/{path}"));
        let data = self.send::<Value>(request.json(&body))?.data;
        let data = data.unwrap_or_default();
        let added = data["addItems"].as_array().into_iter().flatten();
        Ok(added.filter_map(|item| number(&item["id"])).collect())
    }
}

fn number(value: &Value) -> Option<u64> {
    let number = value.as_u64().or_else(|| value.as_str()?.parse().ok());
    number.filter(|number| *number != 0)
}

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
            self.filter_type,
            self.rarity,
            (self.is_legacy == Some(true)).then(|| "Legacy".into()),
            (self.is_homebrew == Some(true)).then(|| "Homebrew".into()),
        ];
        let detail = detail.into_iter().flatten().filter(|s| !s.is_empty());
        Definition {
            id: self.id,
            kind: self.entity_type_id,
            bundle: self.bundle_size.unwrap_or(1).max(1),
            pack: self.is_pack == Some(true),
            container: self.is_container == Some(true),
            name: self.name,
            detail: detail.collect::<Vec<_>>().join(" · "),
        }
    }
}

fn catalog(
    mut load: impl FnMut(usize) -> Result<Envelope<Vec<Entry>>, String>,
) -> Result<Vec<Definition>, String> {
    let first = load(0)?;
    let pages = first.pagination.map_or(1, |p| p.total.div_ceil(PAGE_SIZE));
    let mut entries = first.data.ok_or(INVALID)?;
    for page in 1..pages {
        entries.extend(
            load(page)?
                .data
                .filter(|more| !more.is_empty())
                .ok_or(INVALID)?,
        );
    }
    entries.retain(|entry| {
        entry.can_be_added_to_inventory == Some(true)
            && entry.entity_type_id != CUSTOM
            && !entry.name.trim().is_empty()
    });
    let mut definitions: Vec<_> = entries.into_iter().map(Entry::definition).collect();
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
    let uses = data
        .party_restrictions
        .into_iter()
        .chain(data.party_infusions);
    let in_use: Option<HashSet<_>> =
        (uses.flatten().map(|row| number(&row["inventoryMappingId"]))).collect();
    let in_use = in_use.ok_or(INVALID)?;
    let mut ids = HashSet::new();
    let mut names = HashMap::<String, usize>::new();
    let (mut rows, mut bags) = (Vec::new(), Vec::new());
    let mut children = HashMap::<u64, Vec<Item>>::new();
    for raw in data.party_items {
        let id = number(&raw["id"]).ok_or(INVALID)?;
        let key = (Some(id), number(&raw["entityTypeId"]));
        let attributes = values.remove(&key).unwrap_or_default();
        let (item, bag) = item(id, raw, attributes, in_use.contains(&id))?;
        let raw = &item.raw[0];
        let parent = number(&raw["containerEntityId"]).ok_or(INVALID)?;
        let kind = number(&raw["containerEntityTypeId"]);
        let loose = kind == Some(CAMPAIGN) && parent == campaign;
        if !ids.insert(id) || !(loose || (kind == Some(CONTAINER) && !bag)) {
            return Err(INVALID.into());
        }
        if bag {
            *names.entry(item.name.to_lowercase()).or_default() += 1;
            bags.push(item);
        } else if loose {
            rows.push(item);
        } else {
            children.entry(parent).or_default().push(item);
        }
    }
    let order = |item: &Item| (natural_key(&item.name), item.id);
    rows.sort_by_cached_key(order);
    bags.sort_by_cached_key(order);
    for mut bag in bags {
        let name = bag.name.to_lowercase();
        if names[&name] > 1 || name == "party inventory" || name == "loose items" {
            bag.name = format!("{} #{}", bag.name, bag.id);
        }
        let (id, name) = (bag.id, bag.name.clone());
        let mut stacks = children.remove(&id).unwrap_or_default();
        for stack in &mut stacks {
            let name = name.clone();
            stack.location = Some(Bag { id, name });
        }
        stacks.sort_by_cached_key(order);
        bag.contents = Some(stacks.len());
        if !stacks.is_empty() && bag.blocked.is_none() {
            bag.blocked = Some("To remove this container, empty it first. Move items you want to keep on D&D Beyond.".into());
        }
        rows.push(bag);
        rows.extend(stacks);
    }
    // A stack may arrive before its bag, but never without it.
    children
        .is_empty()
        .then_some(rows)
        .ok_or_else(|| INVALID.into())
}

fn item(id: u64, raw: Value, attributes: Vec<Value>, in_use: bool) -> Result<(Item, bool), String> {
    let attribute = |kind: u64| {
        let value = attributes.iter().find(|value| value["typeId"] == kind)?;
        value["value"].as_str().filter(|words| !words.is_empty())
    };
    let quantity = raw["quantity"].as_u64().and_then(|n| n.try_into().ok());
    let quantity = quantity.ok_or(INVALID)?;
    let entry = serde_json::from_value::<Entry>(raw["definition"].clone());
    let definition = entry.ok().map(Entry::definition);
    let bag = definition.as_ref().is_some_and(|d| d.container);
    let known = |d: &Definition| d.id > 0 && d.kind > 0 && !d.name.trim().is_empty();
    let invalid = quantity == 0
        || !definition.as_ref().is_some_and(known)
        || (bag && number(&raw["entityTypeId"]) != Some(CONTAINER));
    let in_use = in_use || raw["equipped"] == true || raw["isAttuned"] == true;
    let empty = |coins: &Value| {
        let amounts = coins.as_object().map(|coins| coins.values());
        amounts.is_some_and(|mut amounts| amounts.all(|n| *n == 0 || n.is_null()))
    };
    let blocked = if invalid {
        Some("Check this item on D&D Beyond.")
    } else if in_use {
        Some("This item is in use. Release it on D&D Beyond first.")
    } else if !raw["currency"].is_null() && !empty(&raw["currency"]) {
        Some("Move the coins out of this container on D&D Beyond first.")
    } else {
        None
    };
    let uses = &raw["limitedUse"];
    let charges = uses["maxUses"].as_u64().map(|max| {
        let left = max.saturating_sub(uses["numberUsed"].as_u64().unwrap_or(0));
        format!("{left} of {max} charges left")
    });
    let detail = charges.into_iter().chain(attribute(9).map(str::to_owned));
    let name = attribute(8).or(definition.as_ref().map(|d| &*d.name));
    let item = Item {
        id,
        name: name.unwrap_or("Unknown item").to_owned(),
        quantity,
        location: None,
        contents: None,
        can_store: bag && !invalid && !in_use,
        detail: detail.collect::<Vec<_>>().join(" · "),
        blocked: blocked.map(str::to_owned),
        definition,
        raw: Value::Array(vec![raw, Value::Array(attributes)]).into(),
    };
    Ok((item, bag))
}

impl Item {
    pub fn can_adjust(&self) -> bool {
        self.blocked.is_none() && self.contents.is_none() && !self.whole_only()
    }

    /// A new count of a custom item would replace its notes and description on D&D Beyond.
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
        Change::Add(d, count, bag) => {
            let (parent, kind) = match bag {
                Some(_) if d.loose_only() => {
                    return Err("Add containers and packs to the party inventory.".into());
                }
                Some(bag) => (bag.id, CONTAINER),
                None => (campaign, CAMPAIGN),
            };
            let body = json!({"equipment": [{
                "containerEntityId": parent, "containerEntityTypeId": kind,
                "entityId": d.id, "entityTypeId": d.kind, "quantity": count,
            }]});
            (Method::POST, "v5/inventory/item", body)
        }
        Change::Leave(item, 0) if item.whole_only() => {
            let id = item.definition.as_ref().map(|d| d.id);
            let body = json!({"id": id, "mappingId": item.id, "partyId": campaign});
            (Method::DELETE, "v5.1/custom/item", body)
        }
        Change::Leave(item, 0) => {
            let body = json!({"id": item.id, "removeContainerContents": false});
            (Method::DELETE, "v5/inventory/item", body)
        }
        Change::Leave(item, _) if item.whole_only() => return Err(super::changed(change.name())),
        Change::Leave(item, left) => {
            let body = json!({"id": item.id, "quantity": left});
            (Method::PUT, "v5/inventory/item/quantity", body)
        }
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
        let remove = |n: u32| mutation(45, 63, &Change::Leave(rows[1].clone(), 5 - n));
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
        let set = |n| mutation(45, 63, &Change::Leave(rows[1].clone(), n));
        assert_eq!(
            set(17).unwrap(),
            (
                Method::PUT,
                "v5/inventory/item/quantity",
                json!({"characterId":63,"id":72,"quantity":17})
            )
        );
    }

    #[test]
    fn custom_items_are_removed_whole_with_both_ids() {
        let mut data = entries();
        data["partyItems"][1]["definition"]["entityTypeId"] = json!(988229960);
        let rows = inventory(serde_json::from_value(data).unwrap(), 45).unwrap();
        let remove = |n: u32| mutation(45, 63, &Change::Leave(rows[1].clone(), 5 - n));
        assert!(!rows[1].can_adjust());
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
        let mut strange = coins.clone();
        strange["id"] = json!(76);
        strange["currency"] = json!([{"gp":1}]);
        let mut loose = data["partyItems"][1].clone();
        loose["id"] = json!(75);
        loose["containerEntityId"] = json!(45);
        loose["containerEntityTypeId"] = json!(CAMPAIGN);
        let mappings = data["partyItems"].as_array_mut().unwrap();
        mappings.extend([empty, coins, strange, loose]);
        mappings.reverse();
        let rows = inventory(serde_json::from_value(data).unwrap(), 45).unwrap();
        assert_eq!(
            rows.iter().map(|i| i.id).collect::<Vec<_>>(),
            [75, 71, 72, 73, 74, 76]
        );
        assert_eq!(rows[0].location, None);
        assert_eq!(rows[1].name, "Blue bag #71");
        assert_eq!(rows[2].location.as_ref().unwrap().name, "Blue bag #71");
        assert_eq!(rows[3].name, "Blue bag #73");
        assert_eq!(rows[3].contents, Some(0));
        assert!(rows[3].blocked.is_none() && rows[3].can_store);
        assert!(!rows[3].can_adjust(), "even an empty bag is a container");
        for coins in &rows[4..] {
            assert!(coins.blocked.is_some() && coins.can_store);
        }
    }
}
