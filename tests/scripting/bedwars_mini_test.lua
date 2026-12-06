-- Headless integration test for gamemodes/bedwars_mini

local function has_message(msgs, needle)
    for _, m in ipairs(msgs) do
        if m:find(needle, 1, true) then
            return true
        end
    end
    return false
end

local red = test.spawn_bot("RedPlayer")
local blue = test.spawn_bot("BluePlayer")
test.assert(red ~= nil and blue ~= nil, "both bots spawned")

test.command(red, "/bw join red")
test.command(blue, "/bw join blue")
test.drain_messages(red)
test.drain_messages(blue)

-- Start match -> clones bw_template into bw_match_1
test.command(red, "/bw start")
test.assert(has_message(test.drain_messages(red), "bw_match_1"), "match started in bw_match_1")
test.assert_eq(players.get(red.id).world, "bw_match_1", "red in arena world")
test.assert_eq(players.get(blue.id).world, "bw_match_1", "blue in arena world")
test.assert_eq(players.get(red.id):count_item("iron_ingot"), 8, "red starts with 8 iron")
test.assert_eq(players.get(red.id):count_item("gold_ingot"), 4, "red starts with 4 gold")

-- Interact with Red Shopkeeper NPC and buy Arena Blade (slot 1, 4 gold)
local shops = entities.by_tag("bw_shop")
test.assert_eq(#shops, 2, "two shopkeeper NPCs spawned")
local red_shop = shops[1]
for _, npc in ipairs(shops) do
    local npos = npc:pos()
    if npos and npos.x < 10.0 then
        red_shop = npc
    end
end
test.interact_mob(red, red_shop)
local bought = test.click_modal(red, 1, 0)
test.assert(bought, "bought Arena Blade from shop")
test.assert(has_message(test.drain_messages(red), "Bought Arena Blade"), "shop purchase confirmed")
test.assert_eq(players.get(red.id):count_item("gold_ingot"), 0, "spent 4 gold ingots")
test.assert(players.get(red.id):count_item("iron_sword") >= 1, "received Arena Blade")

-- Red cannot break their own bed at (4, 32, 2)
local arena = worlds.get("bw_match_1")
test.assert_eq(arena:get_block({ x = 4, y = 32, z = 2 }), "bed", "red bed exists")
test.break_block(red, { x = 4, y = 32, z = 2 })
test.assert(has_message(test.drain_messages(red), "cannot break your own bed"), "own bed protected")
test.assert_eq(arena:get_block({ x = 4, y = 32, z = 2 }), "bed", "red bed still intact")

-- Blue teleports next to Red's bed and destroys it
players.get(blue.id):teleport({ x = 4.5, y = 32.0, z = 3.5 }, arena)
test.tick(2)
test.drain_messages(red)
test.break_block(blue, { x = 4, y = 32, z = 2 })
test.assert_eq(arena:get_block({ x = 4, y = 32, z = 2 }), "air", "blue destroyed red bed")
test.assert(has_message(test.drain_messages(red), "RED BED DESTROYED"), "broadcasted bed destruction")

-- Generator ticks (>2.0s = 45 ticks) grant iron ingots
local iron_before = players.get(red.id):count_item("iron_ingot")
test.tick(45)
test.assert(players.get(red.id):count_item("iron_ingot") > iron_before, "generator produced iron")

-- End match -> evacuates players and destroys arena world
test.command(red, "/bw end blue")
test.assert(worlds.get("bw_match_1") == nil, "arena world destroyed after match")
test.assert_eq(players.get(red.id).world, "overworld", "red returned to lobby")
test.assert_eq(players.get(blue.id).world, "overworld", "blue returned to lobby")
