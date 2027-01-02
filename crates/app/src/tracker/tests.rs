use tracker_core::{Categories, Layer, Visibility};

use super::Tracker;
use crate::demo;

fn data() -> tracker_core::MarkerData {
    demo::markers(500, &Categories::builtin())
}

#[test]
fn everything_survives_restart_and_maps_keep_their_places() {
    let mut t = Tracker::for_test(data());
    t.create_profile("Второй", 0);
    t.change_view(|v| v.show_spoilers = true);
    t.select(Some(0));
    t.toggle_found();
    let id = t.marker(0).id.clone();
    t.annotate(t.profile.id, &id, |a| a.note = "заметка".into());
    t.set_viewpoint(tracker_core::Viewpoint {
        center: [1.0, 2.0],
        zoom: 3.0,
    });
    t.set_layer(Layer::Dlc);
    t.set_viewpoint(tracker_core::Viewpoint {
        center: [4.0, 5.0],
        zoom: 6.0,
    });
    t.save_view();

    let mut t = t.reopen(data());
    assert_eq!(t.profile.name, "Второй");
    assert!(t.status(0).found());
    assert_eq!(t.annotation(&id).note, "заметка");
    assert_eq!(t.view().layer(), Layer::Dlc);
    assert_eq!(
        (t.view().dlc_view.zoom, t.view().base_view.zoom),
        (6.0, 3.0)
    );
    t.undo(false);
    assert!(t.error.is_none());
}

#[test]
fn sets_show_their_things_in_title_and_search() {
    use crate::i18n::{self, t};
    use tracker_core::{Item, Names, localized};
    let names = |ru: &str, en: &str| -> Names {
        [("ru", ru), ("en", en)]
            .map(|(l, n)| (l.to_string(), n.to_string()))
            .into()
    };
    let armor = |ru: &str, en: &str| Item {
        name: names(ru, en),
        count: 1,
        category: Some("armor".into()),
        ..Default::default()
    };
    let knight = vec![
        armor("Шлем карианского рыцаря", "Carian Knight Helm"),
        armor("Доспех карианского рыцаря", "Carian Knight Armor"),
        armor("Перчатки карианского рыцаря", "Carian Knight Gauntlets"),
        armor("Поножи карианского рыцаря", "Carian Knight Greaves"),
    ];
    let ash = Item {
        category: Some("ash_of_war".into()),
        ..armor("Пепел Войны: Святая земля", "Ash of War: Holy Ground")
    };
    let sentinel = vec![
        ash,
        armor("Шлем Стража Древа", "Tree Sentinel Helm"),
        armor("Доспех Стража Древа", "Tree Sentinel Armor"),
        armor("Перчатки Стража Древа", "Tree Sentinel Gauntlets"),
        armor("Поножи Стража Древа", "Tree Sentinel Greaves"),
    ];
    let boss_loot = vec![
        armor("Шлем палача", "Executioner Helm"),
        armor("Доспех палача", "Executioner Armor"),
    ];
    let mut data = data();
    let mut add = |id: &str, category: &str, name: Names, items: Vec<Item>| {
        let mut marker = data.markers[0].clone();
        marker.id = id.into();
        marker.category = category.into();
        marker.name = name;
        marker.items = items;
        marker.region = Some("Запад".into());
        data.markers.push(marker);
    };
    add("knight", "armor", knight[0].name.clone(), knight);
    add("sentinel", "ash_of_war", sentinel[0].name.clone(), sentinel);
    add("boss", "boss", names("Палач", "Executioner"), boss_loot);
    let mut t = Tracker::for_test(data);
    let at = |t: &Tracker, id: &str| t.index_of(id).unwrap();
    let [knight, sentinel, boss] = ["knight", "sentinel", "boss"].map(|id| at(&t, id));

    // The app language is shared by all tests, so compare with the name in that language.
    let shown = |t: &Tracker, i: usize, n: usize| {
        localized(&t.marker(i).items[n].name, &i18n::current()).to_string()
    };
    assert_eq!(t.title(knight), format!("{} +3", shown(&t, knight, 0)));
    assert_eq!(t.title(sentinel), format!("{} +4", shown(&t, sentinel, 0)));
    assert_eq!(t.title(boss), t.name(boss), "a boss has its own name");

    for (query, i, n) in [
        ("шлем карианского рыцаря", knight, 0),
        ("carian knight armor", knight, 1),
        ("tree sentinel helm", sentinel, 1),
        ("tree sentinel", sentinel, 1),
        ("поножи стража древа", sentinel, 4),
        ("holy ground", sentinel, 0),
        ("executioner armor", boss, 1),
    ] {
        assert_eq!(t.search(query), [i], "{query}: one row per marker");
        let (name, category, found) = t.result(i, query);
        assert_eq!(found, Some(n), "{query}");
        assert_eq!(name, shown(&t, i, n), "{query}");
        let own = t.marker(i).items[n].category.clone().unwrap();
        assert_eq!(category, t!(format!("category.{own}")), "{query}");
    }
    assert_eq!(
        t.result(boss, "executioner"),
        (t.name(boss), t.category_name(boss), None),
        "the marker name is as good as an item"
    );

    t.travel_to(sentinel);
    t.found_item = Some(1);
    t.travel_to(knight);
    assert_eq!(
        t.found_item, None,
        "another marker opens without a found item"
    );

    t.change_view(|view| view.show_spoilers = false);
    assert!(t.search("tree sentinel helm").is_empty());
    for i in [knight, sentinel, boss] {
        assert_eq!(
            t.title(i),
            t.name(i),
            "a hidden set does not give itself away"
        );
        let (name, _, found) = t.result(i, "tree sentinel helm");
        assert_eq!((name, found), (t.name(i), None));
    }
}

#[test]
fn summon_sign_names_its_boss_unless_it_is_hidden() {
    let mut data = data();
    let mut boss = data.markers[0].clone();
    (boss.id, boss.category) = ("boss:9".into(), "boss".into());
    boss.flag = Some(9009);
    let mut sign = boss.clone();
    (sign.id, sign.category) = ("sign:9".into(), "summoning_sigil".into());
    sign.flag = None;
    sign.until = Some(tracker_core::Until {
        moves: false,
        flag: 9009,
        text: names("победа над боссом"),
    });
    data.markers.extend([boss, sign]);
    let mut t = Tracker::for_test(data);
    let [boss, sign] = ["boss:9", "sign:9"].map(|id| t.index_of(id).unwrap());
    assert_eq!(t.sign_boss(sign), Some(boss));
    assert_eq!(t.sign_boss(boss), None);
    t.change_view(|v| v.show_spoilers = false);
    assert_eq!(t.sign_boss(sign), None, "the boss is still hidden");
}

#[test]
fn one_summon_per_helper_and_boss() {
    let mut data = data();
    let mut sign = data.markers[0].clone();
    data.markers.clear();
    sign.category = "summoning_sigil".into();
    sign.layer = Layer::Surface;
    sign.flag = None;
    sign.also.clear();
    sign.items.clear();
    for (i, (who, boss)) in [
        ("Helper", 22),
        ("Helper", 22),
        ("Helper", 23),
        ("Friend", 22),
    ]
    .into_iter()
    .enumerate()
    {
        sign.id = format!("sign:{i}");
        sign.name = names(who);
        sign.name.insert("ru".into(), "Союзник".into());
        sign.until = Some(tracker_core::Until {
            moves: false,
            flag: boss,
            text: names("победа"),
        });
        data.markers.push(sign.clone());
    }
    let mut t = Tracker::for_test(data);
    t.change_view(|v| {
        v.show_spoilers = true;
        v.dlc = false;
    });
    assert_eq!(t.siblings(0), [1]);
    t.show_all(true);
    assert_eq!(t.shown().collect::<Vec<_>>(), [0, 2, 3]);
    assert_eq!(t.arena_count(0), Some(2));
    assert_eq!(t.arena_count(2), None);
    assert_eq!(t.search("Helper"), [0, 2]);
    assert_eq!(t.totals.categories["summoning_sigil"].total, 3);
    assert_eq!(t.totals.all.total, 3);
    t.select(Some(1));
    t.toggle_found();
    assert!(t.status(0).found() && t.status(1).found());
    assert!(!t.status(2).found() && !t.status(3).found());
    assert_eq!(t.totals.all.found, 1);
    t.undo(false);
    assert!(!t.status(0).found() && !t.status(1).found());
    // A hidden spot leads to the visible one, and what was
    // written on it before shows on the shared marker.
    assert_eq!(t.active_marker(), Some(0));
    t.travel_to(1);
    assert_eq!(t.active_marker(), Some(0));
    let profile = t.profile.id;
    let old = |favorite, note: &str| tracker_core::Annotation {
        favorite,
        note: note.into(),
    };
    t.store
        .set_annotation(profile, "sign:1", old(true, "старое"))
        .unwrap();
    t.reload().unwrap();
    assert!(t.is_favorite(0));
    t.change_view(|v| v.only_favorites = true);
    assert_eq!(t.shown().collect::<Vec<_>>(), [0]);
    t.change_view(|v| v.only_favorites = false);
    assert_eq!(t.stored_texts(profile, "sign:0").unwrap().0, "старое");
    t.annotate(profile, "sign:0", |a| *a = old(false, "новое"));
    assert_eq!(t.annotation("sign:0"), old(false, "новое"));
    assert_eq!(t.store.annotations(profile).unwrap().len(), 1);
    t.undo(false);
    assert_eq!(t.annotation("sign:0"), old(true, "старое"));
    t.undo(false);
    assert_eq!(t.totals.all.found, 0);
    t.set_save_flags(vec![(22, true)]);
    assert!(!t.status(3).found());
    t.change_view(|v| v.show_spoilers = false);
    assert!(t.siblings(0).is_empty());
}

#[test]
fn random_drops_are_found_with_their_enemies() {
    use tracker_core::{Dropper, RandomDrop};
    let both = |ru: &str, en: &str| -> tracker_core::Names {
        [("ru", ru), ("en", en)]
            .map(|(l, n)| (l.into(), n.into()))
            .into()
    };
    let mut data = data();
    let region = data.markers[0].region.clone().unwrap();
    let from = |ru: &str, en: &str, region: &str| Dropper {
        name: both(ru, en),
        regions: [region.to_string()].into(),
    };
    let drop = |ru: &str, en: &str, category: &str, from: Vec<Dropper>| RandomDrop {
        item: tracker_core::Item {
            name: both(ru, en),
            category: Some(category.into()),
            ..thing("")
        },
        from,
    };
    let knight = || vec![from("Рыцарь-изгнанник", "Banished Knight", &region)];
    data.drops = vec![
        drop(
            "Шлем рыцаря-изгнанника",
            "Banished Knight Helm",
            "armor",
            knight(),
        ),
        drop(
            "Поножи рыцаря-изгнанника",
            "Banished Knight Greaves",
            "armor",
            knight(),
        ),
        drop(
            "Щит рыцаря-изгнанника",
            "Banished Knight's Shield",
            "shield",
            knight(),
        ),
        drop(
            "Фальшион",
            "Falchion",
            "weapon",
            vec![
                from("Получеловек", "Demi-Human", &region),
                from("Скелет", "Skeleton", &region),
                from("Бес", "Imp", "Закрытая область"),
            ],
        ),
        drop(
            "Тесак знамения",
            "Omen Cleaver",
            "weapon",
            vec![from("Знамение", "Omen", "Закрытая область")],
        ),
        drop(
            "Кирка",
            "Pickaxe",
            "weapon",
            vec![Dropper {
                name: Default::default(),
                regions: [region.clone()].into(),
            }],
        ),
    ];
    let mut t = Tracker::for_test(data);
    let rows = |t: &Tracker, query: &str| -> Vec<String> {
        let rows = t.drop_rows(query).into_iter();
        rows.map(|r| format!("{} · {}", r.name, r.about)).collect()
    };
    t.change_view(|v| v.show_spoilers = false);
    assert!(rows(&t, "falchion").is_empty(), "the area is closed");
    t.open_region(&region, true);
    let place = t.region_name(&region);
    let demi = "Falchion · random drop: Demi-Human and 1 more";
    assert_eq!(rows(&t, "falchion"), [demi]);
    assert_eq!(rows(&t, "фальшион"), [demi]);
    assert!(rows(&t, "тесак знамения").is_empty(), "its area is closed");
    let knight = format!("random drop: Banished Knight, {place}");
    let helm = format!("Banished Knight Helm · {knight}");
    assert_eq!(rows(&t, "banished knight helm"), [helm]);
    let set = format!("Banished Knight Helm +1 · {knight}");
    let shield = format!("Banished Knight's Shield · {knight}");
    assert_eq!(rows(&t, "banished knight"), [set, shield]);
    let nameless = format!("Pickaxe · random drop: common enemy, {place}");
    assert_eq!(rows(&t, "pickaxe"), [nameless]);
    t.change_view(|v| v.show_spoilers = true);
    assert_eq!(rows(&t, "omen cleaver").len(), 1);
}

/// A world with one shop: merchant `npc` and boss `lord` with a remembrance, both in the same region.
fn shop(goods: Vec<tracker_core::Goods>) -> Tracker {
    Tracker::for_test(shop_data(goods))
}

fn shop_data(goods: Vec<tracker_core::Goods>) -> tracker_core::MarkerData {
    use tracker_core::{Character, Place};
    let mut data = data();
    let mut npc = data.markers[0].clone();
    npc.id = "npc".into();
    npc.category = "merchant".into();
    npc.name = names("Эния");
    npc.flag = None;
    npc.items = vec![];
    npc.region = None;
    npc.place = Some(Place {
        person: "p".into(),
        hidden: vec![],
    });
    let mut boss = data.markers[0].clone();
    boss.id = "lord".into();
    boss.category = "legendary_boss".into();
    boss.name = names("Мессмер");
    boss.flag = Some(9001);
    boss.region = None;
    boss.items = vec![thing("Воспоминание Копейщика")];
    let mut bell = boss.clone();
    bell.id = "bell".into();
    bell.category = "bell_bearing".into();
    bell.name = names("Сфера рудокопа");
    bell.flag = Some(9002);
    bell.items = vec![thing("Сфера рудокопа")];
    data.markers.extend([npc, boss, bell]);
    data.characters.push(Character {
        id: "p".into(),
        shop: goods,
        ..Default::default()
    });
    data
}

fn names(text: &str) -> tracker_core::Names {
    ["ru", "en"].map(|l| (l.into(), text.into())).into()
}

fn thing(name: &str) -> tracker_core::Item {
    tracker_core::Item {
        name: names(name),
        count: 1,
        ..Default::default()
    }
}

fn goods(name: &str, after: Option<tracker_core::After>) -> tracker_core::Goods {
    tracker_core::Goods {
        item: thing(name),
        category: "armor".into(),
        price: 1,
        release: Some(9100),
        after,
        ..Default::default()
    }
}

#[test]
fn goods_say_what_brings_them_and_keep_secrets() {
    use crate::i18n::t;
    use tracker_core::After;
    let helm = goods("Шлем Мессмера", Some(After::Boss("lord".into())));
    let stone = goods("Камень", Some(After::Give(thing("Сфера рудокопа"))));
    let mut t = shop(vec![helm.clone(), stone.clone()]);
    let own = goods("Меч", Some(After::Note(names("Есть только в издании"))));
    let says = |t: &Tracker, goods: &tracker_core::Goods| t.release(goods).unwrap();
    assert_eq!(says(&t, &helm), t!("shop.after_boss", name = "Мессмер"));
    assert_eq!(
        says(&t, &stone),
        t!("shop.after_item", item = "Сфера рудокопа")
    );
    assert_eq!(says(&t, &own), "Есть только в издании");
    assert_eq!(says(&t, &goods("Меч", None)), t!("shop.later"));

    t.change_view(|view| view.show_spoilers = false);
    assert_eq!(says(&t, &helm), t!("shop.after_hidden_boss"));
    assert_eq!(says(&t, &stone), t!("shop.after_hidden_item"));
    t.set_save_flags(vec![(9100, true)]);
    assert_eq!(t.release(&helm), None, "the condition is met");
    let terms = |t: &Tracker| t.terms(&helm, false).to_string();
    assert!(terms(&t).ends_with(&*t!("shop.endless")));
    t.set_save_flags(vec![(9100, false)]);
    assert!(terms(&t).ends_with(&*t!("shop.after_hidden_boss")));
    assert!(!terms(&t).contains(&*t!("shop.endless")));
}

#[test]
fn sellers_go_before_places_of_the_thing_but_after_the_name_itself() {
    let mut spirit = goods("Прах солдат Мессмера", None);
    spirit.release = None;
    let mut stone = goods("Кузнечный камень", None);
    stone.release = None;
    let mut data = shop_data(vec![spirit, stone]);
    let mut lying = data.markers[0].clone();
    for n in 0..3 {
        lying.id = format!("lot:{n}");
        lying.category = "smithing_stone".into();
        lying.name = names("Кузнечный камень");
        lying.items = vec![thing("Кузнечный камень")];
        lying.flag = Some(9200 + n);
        data.markers.push(lying.clone());
    }
    let t = Tracker::for_test(data);
    let ids = |query| -> Vec<_> {
        let hits = t.search(query).into_iter();
        hits.map(|i| t.marker(i).id.as_str()).collect()
    };
    assert_eq!(ids("мессмер"), ["lord", "npc"]);
    assert_eq!(ids("кузнечный камень"), ["npc", "lot:0", "lot:1", "lot:2"]);
}

#[test]
fn same_names_in_search_show_where_and_found_ones_go_last() {
    let mut data = shop_data(vec![]);
    let mut lying = data.markers[0].clone();
    lying.category = "smithing_stone".into();
    lying.name = names("Кузнечный камень");
    lying.items = vec![thing("Кузнечный камень")];
    for (n, region) in ["Запад", "Восток"].into_iter().enumerate() {
        lying.id = format!("lot:{n}");
        lying.flag = Some(9200 + n as u32);
        lying.region = Some(region.into());
        data.markers.push(lying.clone());
    }
    let mut t = Tracker::for_test(data);
    let rows = |t: &Tracker, query| -> Vec<(String, String)> {
        let rows = t.found_rows(query, 30).0.into_iter();
        rows.map(|r| (t.marker(r.marker).id.clone(), r.about.to_string()))
            .collect()
    };
    let row = |id: &str, about: &str| (id.to_string(), about.to_string());
    assert_eq!(
        rows(&t, "кузнечный камень"),
        [row("lot:0", "Запад"), row("lot:1", "Восток")]
    );
    t.set_save_flags(vec![(9200, true)]);
    assert_eq!(
        rows(&t, "кузнечный камень"),
        [row("lot:1", "Восток"), row("lot:0", "Запад")]
    );
    let boss = t.index_of("lord").unwrap();
    assert_eq!(
        rows(&t, "мессмер"),
        [row("lord", &t.category_name(boss))],
        "without repeats the category stays"
    );
}

#[test]
fn a_thing_with_several_places_is_one_row_and_its_card_names_the_others() {
    let mut data = shop_data(vec![]);
    let mut sphere = data.markers[0].clone();
    sphere.name = names("Сфера Ди");
    sphere.items = vec![thing("Сфера Ди")];
    sphere.category = "bell_bearing".into();
    sphere.flag = Some(9300);
    for id in ["lot:1", "lot:2", "lot:3", "boss:4", "lot:5"] {
        sphere.id = id.into();
        if id == "lot:5" {
            sphere.name = names("Протез");
            sphere.items = vec![thing("Протез")];
        }
        data.markers.push(sphere.clone());
    }
    let mut t = Tracker::for_test(data);
    let at = |id: &str| t.index_of(id).unwrap();
    let [a, b, c, boss] = ["lot:1", "lot:2", "lot:3", "boss:4"].map(at);
    assert_eq!(
        t.siblings(a),
        [b, c],
        "neither a boss nor an item with another name"
    );
    assert!(t.siblings(boss).is_empty());
    assert_eq!(t.search("сфера ди"), [a, boss]);
    let rows = t.found_rows("сфера ди", 30).0;
    assert_eq!(rows[0].about, crate::i18n::t!("search.places", count = 3));
    t.change_view(|view| view.show_spoilers = false);
    assert!(t.siblings(a).is_empty(), "a hidden place is not revealed");
}

#[test]
fn a_shop_does_not_give_away_a_hidden_boss() {
    use tracker_core::After;
    let helm = goods("Шлем Мессмера", Some(After::Boss("lord".into())));
    let mut spear = goods("Копьё Колосажателя", None);
    spear.release = None;
    spear.stock = Some(9101);
    spear.quantity = 1;
    spear.currency = names("Воспоминание Копейщика");
    let mut bread = goods("Хлеб", None);
    bread.release = None;
    let mut data = shop_data(vec![helm.clone(), spear.clone(), bread.clone()]);
    let npc = data.markers.iter_mut().find(|m| m.id == "npc").unwrap();
    // The user has met the merchant but not the boss.
    npc.flag = Some(9003);
    let mut t = Tracker::for_test(data);
    t.change_view(|view| view.show_spoilers = false);
    t.set_save_flags(vec![(9003, true)]);
    let npc = t.index_of("npc").unwrap();
    assert_eq!(t.visibility(npc), Visibility::Full);
    assert_ne!(t.visibility(t.index_of("lord").unwrap()), Visibility::Full);

    let known = |t: &Tracker| [&helm, &spear, &bread].map(|g| t.is_known(g));
    assert_eq!(known(&t), [false, false, true]);
    for query in ["шлем мессмера", "копье колосажателя"] {
        assert!(t.search(query).is_empty(), "{query}");
        assert!(t.sales_like(query).is_empty(), "{query}");
    }
    assert!(t.sellers(&helm.item.name).is_empty());
    assert_eq!(t.search("хлеб"), [npc]);

    t.set_save_flags(vec![(9003, true), (9101, true)]);
    assert_eq!(
        known(&t),
        [false, true, true],
        "bought items were already seen"
    );
    t.set_save_flags(vec![(9003, true), (9001, true)]);
    assert_eq!(known(&t), [true; 3], "the boss is defeated");
    assert_eq!(t.search("шлем мессмера"), [npc]);
}

#[test]
fn edition_goods_leave_the_shop_when_the_save_shows_no_edition() {
    use tracker_core::EDITION_FLAG;
    let mut blade = goods("Меч с обратной заточкой", None);
    blade.release = Some(EDITION_FLAG);
    blade.stock = Some(9101);
    blade.quantity = 1;
    let mut t = Tracker::for_test(shop_data(vec![blade.clone()]));
    let shown = |t: &Tracker| {
        let shelves = t.shelves(&t.markers.characters()[0]);
        (shelves[0].1.len(), t.sales_like("меч").len())
    };
    assert_eq!(shown(&t), (1, 1), "unknown from the save");
    t.set_save_flags(vec![(EDITION_FLAG, true), (9101, false)]);
    assert_eq!(shown(&t), (1, 1));
    let mark = crate::i18n::t!("marker.edition").to_string();
    assert!(t.terms(&blade, false).ends_with(&mark));
    t.set_save_flags(vec![(EDITION_FLAG, false), (9101, false)]);
    assert_eq!(shown(&t), (0, 0));
    t.set_save_flags(vec![(EDITION_FLAG, false), (9101, true)]);
    assert_eq!(shown(&t), (1, 1), "bought stays bought");
}

#[test]
fn merchant_is_found_by_goods_only_when_not_hidden() {
    use tracker_core::{Character, Goods, Item, Place};
    let item = Item {
        name: [("en".to_string(), "Comet Azur".to_string())].into(),
        count: 1,
        ..Default::default()
    };
    let mut data = data();
    let mut shop = data.markers[0].clone();
    shop.id = "npc".into();
    shop.category = "merchant".into();
    shop.flag = None;
    shop.items = vec![];
    shop.region = Some("Запад".into());
    shop.place = Some(Place {
        person: "p".into(),
        hidden: vec![],
    });
    data.markers.push(shop);
    data.characters.push(Character {
        id: "p".into(),
        dead: Some(9003),
        shop: vec![Goods {
            item,
            stock: Some(9100),
            quantity: 1,
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut t = Tracker::for_test(data);
    let npc = t.index_of("npc").unwrap();
    t.change_view(|view| view.show_spoilers = false);
    assert!(t.search("azur").is_empty());
    assert!(t.sales_like("azur").is_empty(), "a hidden one is not named");

    t.change_view(|view| view.show_spoilers = true);
    assert_eq!(t.search("azur"), [npc]);
    assert_eq!(t.sales_like("azur").len(), 1);
    assert!(!t.is_missed(npc));
    // Dead with no bearing: the item is lost unless the user marked it bought.
    t.set_save_flags(vec![(9003, true)]);
    assert!(t.sales_like("azur")[0].lost);
    assert!(t.is_missed(npc));
    t.choose("buy:9100", Some(1));
    assert!(!t.is_missed(npc));
    t.undo(false);
    assert!(t.is_missed(npc), "undo removes the purchase too");
}

#[test]
fn a_character_gone_for_good_is_missed_but_one_who_moved_is_not() {
    use tracker_core::{Character, Place, Until};
    for moves in [false, true] {
        let mut data = data();
        let mut npc = data.markers[0].clone();
        npc.id = "npc".into();
        npc.flag = None;
        npc.until = Some(Until {
            flag: 110,
            text: Default::default(),
            moves,
        });
        npc.place = Some(Place {
            person: "p".into(),
            hidden: vec![],
        });
        data.markers.push(npc);
        data.characters.push(Character {
            id: "p".into(),
            ..Default::default()
        });
        let mut t = Tracker::for_test(data);
        let npc = t.index_of("npc").unwrap();
        assert!(!t.is_missed(npc));
        t.set_save_flags(vec![(110, true)]);
        assert!(t.is_gone(npc));
        assert_eq!(t.is_missed(npc), !moves);
    }
}

#[test]
fn the_button_leads_to_the_character_and_the_map_waits_for_it() {
    let mut t = Tracker::for_test(data());
    t.change_view(|view| view.show_spoilers = false);
    let known = |player| super::Known {
        flags: vec![],
        objects: Default::default(),
        cycle: None,
        player,
        character: None,
    };
    assert!(!t.layer_known(Layer::Underground));
    t.apply_save(known(Some((Layer::Underground, [10.0, 20.0]))));
    assert_eq!((t.travel, t.view().layer()), (None, Layer::Surface));
    t.go_to_player();
    assert_eq!(t.travel.take(), Some([10.0, 20.0]));
    assert_eq!(
        t.view().layer(),
        Layer::Underground,
        "the character is standing there"
    );

    t.apply_save(known(None));
    t.go_to_player();
    assert_eq!((t.player, t.travel), (None, None));
    t.apply_save(known(Some((Layer::Dlc, [1.0, 2.0]))));
    t.create_profile("Другой", 0);
    assert_eq!(t.player, None, "another profile has another character");
}

/// A profile left on the DLC map opens where there's no DLC too.
#[test]
fn without_the_expansion_there_is_no_way_to_its_map() {
    let mut t = Tracker::for_test(data());
    t.set_layer(Layer::Dlc);
    assert_eq!(t.view().layer(), Layer::Dlc);
    let mut base = data();
    base.markers.retain(|m| m.layer != Layer::Dlc);
    let mut t = t.reopen(base);
    assert!(!t.has_dlc());
    assert_eq!(t.view().layer(), Layer::Surface);
    t.set_layer(Layer::Dlc);
    assert_eq!(t.view().layer(), Layer::Surface);
}

/// The player marker isn't a category: the bulk buttons
/// leave it alone, its own button brings it back.
#[test]
fn hidden_player_survives_show_all() {
    let mut t = Tracker::for_test(data());
    t.player = Some((Layer::Surface, [10.0, 20.0]));
    t.change_view(|view| view.hide_player = true);
    t.show_all(true);
    assert!(t.view().hide_player);
    t.go_to_player();
    assert!(!t.view().hide_player);
    t.show_all(false);
    assert!(!t.view().hide_player);
}

/// Every profile has a pencil: editing another one doesn't touch the open one.
/// The character is picked in the profile dialog, for the open one or another, and can be unbound.
#[test]
fn a_character_is_bound_and_unbound_per_profile() {
    use tracker_core::Status::*;
    let mut data = data();
    for m in &mut data.markers {
        m.flag = None;
    }
    data.markers[0].flag = Some(1);
    let mut t = Tracker::for_test(data);
    let first = t.profile.id;
    let save = tracker_core::SaveBinding {
        path: "ER0000.sl2".into(),
        slot: 1,
    };
    let known = || super::Known {
        flags: vec![(1, true)],
        ..Default::default()
    };
    t.create_profile("Второй", 0);
    t.bind_profile(first, &save, known());
    assert_eq!((t.profile.save.as_ref(), t.status(0)), (None, Unknown));
    let saved = |t: &Tracker| {
        let first = t.profiles.iter().find(|p| p.id == first).unwrap();
        first.save.clone()
    };
    assert_eq!(saved(&t), Some(save.clone()));
    t.switch_profile(first);
    assert_eq!(t.status(0), Save(true));

    t.unbind_profile(first);
    assert_eq!((t.profile.save.clone(), saved(&t)), (None, None));
    assert_eq!(t.status(0), Save(true), "what came from the save stays");
    t.bind_profile(first, &save, known());
    assert_eq!(saved(&t), Some(save));
    assert!(t.error.is_none());
}

fn person(name: &str, set: bool, cycle: u32) -> super::Known {
    super::Known {
        flags: vec![(1, set)],
        cycle: Some(cycle),
        character: Some(tracker_save::Character {
            slot: 0,
            name: name.into(),
            level: 9,
            played: 100,
        }),
        ..Default::default()
    }
}

/// One marker with flag 1 and a profile bound to a character who found it.
fn bound_to_anna() -> Tracker {
    let mut data = data();
    for m in &mut data.markers {
        m.flag = None;
    }
    data.markers[0].flag = Some(1);
    let mut t = Tracker::for_test(data);
    let save = tracker_core::SaveBinding {
        path: "ER0000.sl2".into(),
        slot: 0,
    };
    // Bound before the program started remembering names: the name is stored silently.
    t.bind_profile(t.profile.id, &save, Default::default());
    t.apply_save(person("Анна", true, 1));
    assert_eq!(t.profile.save_name.as_deref(), Some("Анна"));
    t.select(Some(3));
    t.mark(Some(true));
    t
}

#[test]
fn another_character_in_the_slot_gets_a_profile_of_its_own() {
    use tracker_core::Status::*;
    let mut t = bound_to_anna();
    let first = t.profile.id;
    // Its cycle is lower, but it's not an old copy.
    t.apply_save(person("Борис", false, 0));
    assert!(t.stranger.is_some() && t.save_error.is_none());
    assert_eq!([0, 3].map(|i| t.status(i)), [Save(true), Manual(true)]);
    assert!(t.character.is_none());

    t.move_stranger_out();
    assert_eq!(t.profile.name, "Борис");
    assert!(t.profile.save.is_some() && t.stranger.is_none());
    assert_eq!([0, 3].map(|i| t.status(i)), [Save(false), Unknown]);
    t.apply_save(person("Борис", true, 0));
    assert_eq!(t.status(0), Save(true));

    t.switch_profile(first);
    assert!(t.profile.save.is_none(), "its character is gone");
    assert_eq!([0, 3].map(|i| t.status(i)), [Save(true), Manual(true)]);
    assert!(t.error.is_none());
}

#[test]
fn a_renamed_character_keeps_its_profile() {
    use tracker_core::Status::*;
    let mut t = bound_to_anna();
    t.apply_save(person("Жанна", false, 1));
    assert_eq!(t.status(0), Save(true), "nothing changes until decided");
    t.accept_stranger();
    assert!(t.stranger.is_none());
    assert_eq!([0, 3].map(|i| t.status(i)), [Save(false), Manual(true)]);
    t.apply_save(person("Жанна", true, 1));
    assert!(t.stranger.is_none(), "the new name is remembered");
    // The old save copy was restored: asked again, and
    // with it gone the question goes away by itself.
    t.apply_save(person("Анна", false, 1));
    assert!(t.stranger.is_some());
    t.apply_save(person("Жанна", true, 1));
    assert!(t.stranger.is_none());
}

/// After the burning the game cleared a found flag: binding again doesn't lose it.
#[test]
fn unbinding_and_binding_again_keeps_what_the_game_forgot() {
    let mut data = data();
    for m in &mut data.markers {
        m.flag = None;
    }
    data.markers[0].flag = Some(1);
    data.markers[0].until = Some(tracker_core::Until {
        moves: false,
        flag: 300,
        text: Default::default(),
    });
    let mut t = Tracker::for_test(data);
    let save = |slot| tracker_core::SaveBinding {
        path: "ER0000.sl2".into(),
        slot,
    };
    let known = |found, burnt| super::Known {
        flags: vec![(1, found), (300, burnt)],
        cycle: Some(0),
        ..Default::default()
    };
    t.bind_profile(t.profile.id, &save(0), known(true, false));
    t.apply_save(known(false, true));
    for _ in 0..2 {
        assert!(t.status(0).found() && !t.is_missed(0));
        t.unbind_profile(t.profile.id);
        t.bind_profile(t.profile.id, &save(0), known(false, true));
    }
    // And another character really did miss it.
    t.bind_profile(t.profile.id, &save(1), known(false, true));
    assert_eq!(t.status(0), tracker_core::Status::Save(false));
    assert!(t.is_missed(0));
}

#[test]
fn another_profile_is_edited_from_the_side() {
    let mut t = Tracker::for_test(data());
    let first = t.profile.id;
    t.select(Some(3));
    t.toggle_found();
    t.create_profile("Второй", 0x102030);
    let second = t.profile.id;
    assert_eq!(t.profile.color, 0x102030);
    t.select(Some(4));
    t.toggle_found();

    t.update_profile(first, "Первый", 0xABCDEF);
    assert_eq!((t.profile.id, t.profile.color), (second, 0x102030));
    let named = t.profiles.iter().find(|p| p.id == first).unwrap();
    assert_eq!((named.name.as_str(), named.color), ("Первый", 0xABCDEF));
    t.clear_profile(first);
    assert!(t.status(4).found(), "the open profile's marks are intact");
    t.switch_profile(first);
    assert!(!t.status(3).found());
    t.delete_profile(second);
    assert_eq!((t.profile.id, t.profiles.len()), (first, 1));
    assert!(t.error.is_none());
}

#[test]
fn the_first_hint_leaves_for_good_after_either_answer() {
    let fresh = || {
        let mut t = Tracker::for_test(data());
        // Everything is shown for tests, so restore the first-run view.
        t.change_view(|view| view.show_spoilers = false);
        t.welcome = true;
        t
    };
    let mut t = fresh();
    t.click_empty([10.0, 10.0]);
    let region = t.closed_region.clone().unwrap();
    t.open_region(&region, true);
    assert!(t.welcome, "a hand-opened area settles nothing");
    t.change_view(|view| view.show_spoilers = true);
    assert!(!t.welcome);
    t.change_view(|view| view.show_spoilers = false);
    assert!(!t.welcome && !t.reopen(data()).welcome);

    let mut t = fresh();
    let save = tracker_core::SaveBinding {
        path: "ER0000.sl2".into(),
        slot: 0,
    };
    t.bind_profile(t.profile.id, &save, Default::default());
    t.unbind_profile(t.profile.id);
    assert!(!t.welcome);
}

#[test]
fn a_toast_never_undoes_something_else() {
    let mut t = Tracker::for_test(data());
    let first = t.profile.id;
    let found = |t: &mut Tracker| {
        t.select(Some(3));
        t.toggle_found();
        assert!(t.screen.toast.is_some());
    };
    found(&mut t);
    let id = t.marker(3).id.clone();
    t.annotate(first, &id, |a| a.favorite = true);
    assert!(t.screen.toast.is_none(), "undo would remove the star");
    found(&mut t);
    t.create_profile("Второй", 0);
    assert!(
        t.screen.toast.is_none(),
        "another profile has its own history"
    );
    found(&mut t);
    t.switch_profile(first);
    assert!(t.screen.toast.is_none());
}

#[test]
fn clearing_a_profile_is_refused_with_a_save() {
    use tracker_core::Status::*;
    let mut t = Tracker::for_test(data());
    t.select(Some(3));
    t.mark(Some(true));
    t.bind_profile(
        t.profile.id,
        &tracker_core::SaveBinding {
            path: "ER0000.sl2".into(),
            slot: 0,
        },
        super::Known::default(),
    );
    t.clear_profile(t.profile.id);
    assert!(t.error.take().is_some());
    assert_eq!(t.status(3), Manual(true));

    t.create_profile("Без сейва", 0);
    t.select(Some(3));
    t.toggle_found();
    assert!(t.screen.toast.is_some());
    t.clear_profile(t.profile.id);
    assert!(t.error.is_none());
    assert_eq!(t.status(3), Unknown);
    t.undo(false);
    assert_eq!(
        t.status(3),
        Unknown,
        "erased marks do not come back piece by piece"
    );
}

#[test]
fn spoilers_stay_out_of_search_and_layers() {
    let mut t = Tracker::for_test(data());
    t.change_view(|v| v.show_spoilers = false);
    assert_eq!(t.shown().count(), 0, "no area is open");
    assert!(t.search("метка").is_empty());
    assert!(!t.layer_known(Layer::Underground));

    t.click_empty([10.0, 10.0]);
    let region = t.closed_region.clone().unwrap();
    t.open_region(&region, true);
    assert!(t.closed_region.is_none());
    let i = t.shown().next().unwrap();
    assert_eq!(t.visibility(i), Visibility::Masked);
    assert!(!t.name(i).contains("Тестовая метка") && !t.name(i).contains("Test marker"));

    t.select(Some(i));
    t.toggle_found();
    assert_eq!(t.visibility(i), Visibility::Full);
    assert_eq!(t.search("test").len(), 1);
}

#[test]
fn save_marks_known_flags_and_survives_restart() {
    let mut t = Tracker::for_test(data());
    let flagged: Vec<usize> = (0..500).filter(|&i| t.marker(i).flag.is_some()).collect();
    let flag = |t: &Tracker, i: usize| t.marker(flagged[i]).flag;
    let (yes, no) = (flag(&t, 0), flag(&t, 1));
    let flags = t.known_flags(|f| [yes, no].contains(&Some(f)).then_some(Some(f) == yes));
    assert_eq!(flags, [(yes.unwrap(), true), (no.unwrap(), false)]);
    let plant = t.markers.all().iter().find(|m| m.flag.is_none()).unwrap();
    let plant = plant.id.clone();
    let known = super::Known {
        flags,
        objects: [plant.clone()].into(),
        cycle: None,
        player: None,
        character: None,
    };
    assert_eq!(
        t.preview(&known, Some(t.profile.id)),
        (2, flagged.len() - 2)
    );

    let save = tracker_core::SaveBinding {
        path: "ER0000.co2".into(),
        slot: 1,
    };
    t.bind_profile(t.profile.id, &save, known);
    assert!(t.error.is_none());
    let t = t.reopen(data());
    assert_eq!(t.profile.save.as_ref(), Some(&save));
    let status = |i: usize| t.status(flagged[i]);
    use tracker_core::Status::*;
    assert_eq!([0, 1, 2].map(status), [Save(true), Save(false), Unknown]);
    assert_eq!(t.status(t.markers.position(&plant).unwrap()), Save(true));
}

#[test]
fn save_updates_keep_manual_marks_and_open_regions() {
    use tracker_core::Status::*;
    let mut data = data();
    for m in &mut data.markers {
        m.flag = None;
    }
    let grace = &mut data.markers[0];
    (grace.category, grace.flag) = ("site_of_grace".into(), Some(1));
    let region = grace.region.clone().unwrap();
    data.markers[1].flag = Some(2);
    let mut t = Tracker::for_test(data);
    t.change_view(|v| v.show_spoilers = false);
    t.closed_region = Some(region.clone());

    t.set_save_flags(vec![(1, true), (2, true)]);
    assert_eq!([0, 1].map(|i| t.status(i)), [Save(true); 2]);
    assert!(t.regions().any(|r| r.name == region && r.open && !r.manual));
    assert!(t.closed_region.is_none(), "nothing left to offer to open");

    t.select(Some(1));
    t.mark(Some(false));
    let revision = t.revision;
    t.set_save_flags(vec![(1, true), (2, true)]);
    assert_eq!(t.revision, revision, "nothing new in the save");
    t.set_save_flags(vec![(1, false)]);
    assert_eq!(
        [0, 1].map(|i| t.status(i)),
        [Save(false), Manual(false)],
        "the manual choice wins"
    );
    t.mark(None);
    assert_eq!(t.status(1), Save(true), "no new data on flag 2");

    t.update_from_save(Err("сбой".into()));
    assert!(t.save_error.as_ref().unwrap().contains("сбой"));
    assert_eq!(t.status(1), Save(true));
    assert!(t.error.is_none());
}

/// The game changed the format of the collected list,
/// or game markers didn't load: what was there stays.
#[test]
fn an_unread_list_of_gathered_things_takes_nothing_away() {
    use tracker_core::Status::*;
    let mut t = Tracker::for_test(data());
    let plant = t.markers.all().iter().position(|m| m.flag.is_none());
    let plant = plant.unwrap();
    let read = |ids: &[&str], cycle| super::Known {
        objects: ids.iter().map(|id| id.to_string()).collect(),
        cycle: Some(cycle),
        ..Default::default()
    };
    let id = t.marker(plant).id.clone();
    t.apply_save(read(&[&id], 0));
    t.apply_save(read(&[], 0));
    assert_eq!(t.status(plant), Save(true));
    t.apply_save(read(&[], 1));
    assert_eq!(t.status(plant), Unknown, "new playthrough");
    assert_eq!(t.archive, [(1, 1)]);
}

#[test]
fn save_in_a_new_cycle_archives_marks_before_clearing_them() {
    use tracker_core::Status::*;
    let mut data = data();
    for m in &mut data.markers {
        m.flag = None;
    }
    data.markers[0].flag = Some(1);
    data.markers[1].flag = Some(2);
    let mut t = Tracker::for_test(data);
    let save = |slot| tracker_core::SaveBinding {
        path: "ER0000.co2".into(),
        slot,
    };
    let known = |set, cycle| super::Known {
        flags: vec![(1, set), (2, set)],
        objects: Default::default(),
        cycle,
        player: None,
        character: None,
    };

    // First binding already in NG+: the number without an archive.
    t.bind_profile(t.profile.id, &save(0), known(true, Some(1)));
    assert_eq!((t.playthrough.shown(), t.archive.len()), (2, 0));
    t.select(Some(2));
    t.mark(Some(true));

    // An old copy and an unread number change nothing, rebinding included.
    for cycle in [Some(0), None] {
        t.apply_save(known(false, cycle));
        assert!(t.save_error.take().is_some());
        t.bind_profile(t.profile.id, &save(0), known(false, cycle));
        assert!(t.save_error.take().is_some());
        assert_eq!((t.playthrough.shown(), t.archive.len()), (2, 0));
        assert_eq!(t.status(0), Save(true));
    }

    t.apply_save(known(false, Some(2)));
    assert_eq!(t.playthrough.shown(), 3);
    assert_eq!(t.archive, [(2, 3)], "two from the save and one manual");
    assert_eq!([0, 2].map(|i| t.status(i)), [Save(false), Unknown]);
    assert!(t.notice.is_some() && t.save_error.is_none() && t.error.is_none());

    // A different character: no playthroughs are added, even with a higher cycle.
    t.bind_profile(t.profile.id, &save(1), known(true, Some(5)));
    assert_eq!((t.playthrough.shown(), t.archive.len()), (6, 1));
    t.bind_profile(t.profile.id, &save(0), known(true, Some(0)));
    assert_eq!((t.playthrough.shown(), t.archive.len()), (1, 1));

    let t = t.reopen(self::data());
    assert_eq!((t.playthrough.shown(), t.archive.len()), (1, 1));
}

#[test]
fn places_and_their_bosses_link_both_ways() {
    let mut data = data();
    data.markers.truncate(8);
    for (n, m) in data.markers.iter_mut().enumerate() {
        let (category, parent) = [
            ("dungeon", None),
            ("boss", Some(0)),
            ("legacy_dungeon", None),
            ("great_boss", Some(2)),
            ("legendary_boss", Some(2)),
            ("evergaol", None),
            // A non-boss, and a boss outside a dungeon, aren't linked to anything.
            ("weapon", Some(0)),
            ("boss", None),
        ][n];
        m.category = category.into();
        m.parent = parent.map(|p: usize| format!("test:{p}"));
        m.id = format!("test:{n}");
        m.flag = None;
    }
    let mut t = Tracker::for_test(data);
    t.change_view(|v| v.show_spoilers = true);
    let linked = |t: &Tracker| (0..8).map(|i| t.linked(i)).collect::<Vec<_>>();
    let [none, one, two] = [vec![], vec![0], vec![3, 4]];
    assert_eq!(
        linked(&t),
        [
            vec![1],
            one,
            two,
            vec![2],
            vec![2],
            none.clone(),
            none.clone(),
            none
        ]
    );

    t.travel_to(3);
    assert_eq!(t.active_marker(), Some(3));
    assert!(t.travel.is_some());

    // Regions closed: a fully hidden one is in neither rows nor line ends.
    t.change_view(|v| v.show_spoilers = false);
    assert_eq!(t.visibility(1), Visibility::Hidden);
    assert!(t.linked(0).is_empty() && t.linked(1).is_empty());
    // Region opened: the link is there, but the boss name is neutral.
    let regions: Vec<String> = t.regions().map(|r| r.name.clone()).collect();
    for region in regions {
        t.open_region(&region, true);
    }
    assert_eq!(t.visibility(1), Visibility::Masked);
    assert_eq!(t.linked(0), [1]);
    assert!(!t.name(1).contains("Тестовая метка") && !t.name(1).contains("Test marker"));
}

#[test]
fn written_links_are_seen_from_both_sides() {
    let mut data = data();
    data.markers.truncate(4);
    for (n, m) in data.markers.iter_mut().enumerate() {
        (m.category, m.parent) = (["puzzle", "gesture", "boss", "weapon"][n].into(), None);
        m.id = format!("test:{n}");
        m.flag = None;
    }
    data.markers[0].links = ["test:1", "test:2", "нет такой"].map(String::from).into();
    // The same link from the other side doesn't repeat.
    data.markers[1].links = vec!["test:0".into()];
    let mut t = Tracker::for_test(data);
    t.change_view(|v| v.show_spoilers = true);
    let linked: Vec<_> = (0..4).map(|i| t.linked(i)).collect();
    assert_eq!(linked, [vec![1, 2], vec![0], vec![0], vec![]]);
    assert_eq!(t.lines(1), [0]);

    t.change_view(|v| v.show_spoilers = false);
    assert!(t.linked(0).is_empty(), "a fully hidden one is absent");
}

#[test]
fn same_points_of_a_puzzle_share_a_row() {
    let mut data = data();
    data.markers.truncate(6);
    let ids = [
        "puzzle:a",
        "puzzle:a:1",
        "puzzle:a:2",
        "puzzle:a:3",
        "x:1",
        "x:2",
    ];
    let names = [
        "Останки",
        "Огонь",
        "Огонь",
        "Черепаха",
        "Награда",
        "Награда",
    ];
    for (n, m) in data.markers.iter_mut().enumerate() {
        let category = if n < 4 { "puzzle" } else { "weapon" };
        (m.id, m.category) = (ids[n].into(), category.into());
        m.name = [("ru".to_string(), names[n].to_string())].into();
        (m.parent, m.flag) = (None, None);
    }
    data.markers[0].links = ids[1..].iter().map(|id| id.to_string()).collect();
    let mut t = Tracker::for_test(data);
    t.change_view(|v| v.show_spoilers = true);
    assert_eq!(t.link_rows(0), [(1, 2), (3, 1), (4, 1), (5, 1)]);
    assert_eq!(t.linked(0).len(), 5, "lines go to all of them");
    t.select(Some(1));
    t.toggle_found();
    assert_eq!(t.link_rows(0)[0], (2, 2), "to the first one not found");
    t.select(Some(2));
    t.toggle_found();
    assert_eq!(t.link_rows(0)[0], (1, 2));
}

#[test]
fn renewables_have_their_own_switch() {
    let mut data = data();
    let plant = &mut data.markers[1];
    (plant.category, plant.flag) = ("renewable".into(), None);
    let layer = plant.layer;
    let mut t = Tracker::for_test(data);
    t.set_layer(layer);
    t.show_all(true);
    assert!(!t.shown().any(|i| i == 1), "Show all leaves them off");
    let name = tracker_core::localized(&t.marker(1).name, "en").to_string();
    assert!(
        t.search(&name).contains(&1),
        "search finds them even when off"
    );
    t.change_view(|v| v.show_renewables = true);
    assert!(t.shown().any(|i| i == 1));
    t.select(Some(1));
    t.toggle_found();
    assert!(!t.status(1).found());
}

#[test]
fn missable_leaves_the_map_and_keeps_what_was_found() {
    let mut data = data();
    let layer = data.markers[0].layer;
    for (i, m) in data.markers.iter_mut().take(2).enumerate() {
        m.layer = layer;
        m.flag = Some(i as u32 + 1);
        m.until = Some(tracker_core::Until {
            moves: false,
            flag: 300,
            text: Default::default(),
        });
    }
    let mut t = Tracker::for_test(data);
    t.set_layer(layer);
    t.set_save_flags(vec![(1, true), (2, false)]);
    assert!(t.shown().any(|i| i == 0) && t.shown().any(|i| i == 1));
    t.change_view(|v| v.only_missable = true);
    assert_eq!(t.shown().count(), 2);
    t.change_view(|v| v.only_missable = false);

    // The event: the game cleared the found flag too.
    t.set_save_flags(vec![(1, false), (2, false), (300, true)]);
    assert!(!t.shown().any(|i| i < 2));
    assert!(t.status(0).found() && !t.is_missed(0));
    assert!(!t.status(1).found() && t.is_missed(1));
    assert!(t.missed().contains(&1) && !t.missed().contains(&0));
    // And on later saves as well.
    t.set_save_flags(vec![(1, false)]);
    assert!(t.status(0).found());
}

#[test]
fn marker_is_shown_by_any_of_its_categories() {
    let mut data = data();
    let enemy = &mut data.markers[1];
    enemy.category = "unique_enemy".into();
    enemy.also = vec!["weapon".into(), "talisman".into()];
    let layer = enemy.layer;
    let mut t = Tracker::for_test(data);
    t.set_layer(layer);
    // An unknown category from someone else's profile file does no harm.
    let mut hide = |categories: &[&str]| {
        let hidden = categories.iter().map(|c| c.to_string()).collect();
        t.change_view(|v| v.hidden_categories = hidden);
        let shown = t.shown().any(|i| i == 1);
        shown.then(|| t.icon_category(1).to_string())
    };
    assert_eq!(hide(&["нет такой"]).unwrap(), "unique_enemy");
    assert_eq!(hide(&["unique_enemy"]).unwrap(), "weapon");
    assert_eq!(hide(&["unique_enemy", "weapon"]).unwrap(), "talisman");
    assert_eq!(hide(&["unique_enemy", "weapon", "talisman"]), None);
}

#[test]
fn custom_markers_and_profiles() {
    let mut t = Tracker::for_test(data());
    t.add_custom([5.0, 6.0]);
    let i = t.active_marker().unwrap();
    assert!(t.is_custom(i));
    let id = t.marker(i).id.clone();
    t.rename_custom(t.profile.id, &id, "Лагерь");
    assert_eq!(t.search("лагерь"), [i]);
    t.set_look(&id, |look| look.color = Some(0xff0000));
    t.set_look(&id, |look| look.icon = Some("shape:2".into()));
    let mut t = t.reopen(data());
    let i = t.index_of(&id).unwrap();
    let look = t.marker(i).look.clone().unwrap();
    assert_eq!(look.icon.as_deref(), Some("shape:2"));
    assert_eq!(look.color, Some(0xff0000));
    let exported = t.profile.id;
    let file = std::env::temp_dir().join("rrm-look-test.json");
    t.export_profile(t.profile.id, &file);
    t.import_profile(&file);
    std::fs::remove_file(&file).ok();
    assert_ne!(t.profile.id, exported);
    let i = t.index_of(&id).unwrap();
    assert_eq!(t.marker(i).look, Some(look));

    t.show_all(false);
    assert_eq!(t.shown().count(), 0);
    t.show_all(true);
    assert!(t.shown().any(|x| x == i));
    t.select(Some(i));
    t.delete_custom();
    assert!(t.selection.is_none() && t.active_marker().is_none());

    let first = t.profile.id;
    t.copy_profile(t.profile.id, "Копия");
    assert_ne!(t.profile.id, first);
    t.create_profile("  ", 0);
    assert!(t.error.take().is_some(), "empty name");
    for id in t.profiles.iter().map(|p| p.id).collect::<Vec<_>>() {
        t.delete_profile(id);
    }
    assert_eq!(
        t.profiles.len(),
        1,
        "the last profile is replaced with a new one"
    );
    assert!(t.error.is_none());
}

#[test]
fn covered_ground_is_only_for_those_who_avoid_spoilers() {
    use tracker_core::fog::{ALL, Piece};
    let mut data = data();
    let id = data.markers[0].id.clone();
    data.markers[0].category = "map_fragment".into();
    for marker in &mut data.markers[1..] {
        marker.fog = vec![1];
    }
    data.pieces = [Layer::Surface, Layer::Underground, Layer::Dlc]
        .map(|layer| Piece {
            layer,
            bit: 0,
            needs: vec![id.clone()],
        })
        .into();
    let mut plain = data.clone();
    plain.pieces.clear();
    plain.markers.iter_mut().for_each(|m| m.fog.clear());
    // "Show everything" and "show everything without a save" turn on the same setting.
    let t = Tracker::for_test(plain);
    let all: Vec<usize> = t.shown().collect();
    drop(t);
    let mut t = Tracker::for_test(data);
    assert_eq!(t.shown().collect::<Vec<_>>(), all);
    assert!(t.pieces().values().all(|found| *found == ALL));
    assert!(!t.status(0).found());

    t.change_view(|view| view.show_spoilers = false);
    assert_eq!(t.shown().collect::<Vec<_>>(), [0], "only the fragment");
    assert!(t.pieces().values().all(|found| *found == 0));
    t.change_view(|view| view.show_spoilers = true);
    assert_eq!(t.shown().collect::<Vec<_>>(), all);
}
