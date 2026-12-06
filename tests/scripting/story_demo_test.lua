-- Headless integration test for gamemodes/story_demo

local function has_message(msgs, needle)
    for _, m in ipairs(msgs) do
        if m:find(needle, 1, true) then
            return true
        end
    end
    return false
end

local hero = test.spawn_bot("Adventurer", { pos = { x = 8.5, y = 5.0, z = 8.5 } })
test.assert(hero ~= nil, "hero bot spawned")

local w = worlds.main()
test.assert_eq(w:get_block({ x = 14, y = 5, z = 8 }), "cobblestone", "crypt gate starts sealed")

-- Locate Archmage Valen NPC and talk to him
local npcs = entities.by_tag("npc_archmage")
test.assert_eq(#npcs, 1, "Archmage Valen NPC spawned")
test.interact_mob(hero, npcs[1])

-- Choose option 0 ("accept") in coroutine dialog
test.drain_messages(hero)
local clicked = test.click_modal(hero, 0, 0)
test.assert(clicked, "selected 'accept' in Valen dialog")

-- Advance 10 ticks (0.5s > 0.2s dramatic pause) for gate opening & boss spawn
test.tick(10)
test.assert_eq(w:get_block({ x = 14, y = 5, z = 8 }), "air", "crypt gate opened after dialog")
test.assert(has_message(test.drain_messages(hero), "stone gate shatters"), "received gate shatter message")
test.assert(players.get(hero.id):count_item("diamond_sword") >= 1, "received Runeblade of Valen")

local bosses = entities.by_tag("crypt_boss")
test.assert_eq(#bosses, 1, "Crypt Guardian boss spawned")

-- Check /story status
test.command(hero, "/story status")
test.assert(has_message(test.drain_messages(hero), "gate_opened=yes"), "/story status shows gate opened")

-- Reset story via /story reset
test.command(hero, "/story reset")
test.assert(has_message(test.drain_messages(hero), "Story Demo progress reset"), "/story reset confirmed")
test.assert_eq(w:get_block({ x = 14, y = 5, z = 8 }), "cobblestone", "crypt gate resealed")
test.assert_eq(#entities.by_tag("crypt_boss"), 0, "boss cleaned up on reset")
