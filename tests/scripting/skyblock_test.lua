-- Headless integration test for gamemodes/skyblock

local function has_message(msgs, needle)
    for _, m in ipairs(msgs) do
        if m:find(needle, 1, true) then
            return true
        end
    end
    return false
end

local bot = test.spawn_bot("SkyPioneer")
test.assert(bot ~= nil, "bot spawned")
test.drain_messages(bot)

-- Provision first island via /is
test.command(bot, "/is")
local msgs = test.drain_messages(bot)
test.assert(has_message(msgs, "SkyBlock Island #1"), "/is creates island #1")

local p = players.get(bot.id)
test.assert_eq(p.world, "skyblock_islands", "player teleported to skyblock_islands")

local sb_world = worlds.get("skyblock_islands")
test.assert(sb_world ~= nil, "skyblock_islands world exists")
test.assert_eq(sb_world:get_block({ x = 2, y = 34, z = 2 }), "grass", "pasted starter island grass block")
test.assert_eq(sb_world:get_block({ x = 1, y = 35, z = 2 }), "chest", "pasted starter island chest")

-- Open Grid GUI shop and buy Sky Pickaxe (slot 2, cost 50c)
test.command(bot, "/is shop")
local clicked = test.click_modal(bot, 2, 0)
test.assert(clicked, "clicked shop slot 2")
local shop_msgs = test.drain_messages(bot)
test.assert(has_message(shop_msgs, "Purchased Sky Pickaxe"), "purchased Sky Pickaxe from shop")
test.assert(players.get(bot.id):count_item("iron_pickaxe") >= 1, "received Sky Pickaxe in inventory")

-- Reset island via /is reset
test.command(bot, "/is reset")
test.assert(has_message(test.drain_messages(bot), "has been reset"), "/is reset confirmed")
