-- Headless integration test for gamemodes/parkour

local function has_message(msgs, needle)
    for _, m in ipairs(msgs) do
        if m:find(needle, 1, true) then
            return true
        end
    end
    return false
end

local bot = test.spawn_bot("ParkourRunner", { op = false })
test.assert(bot ~= nil, "bot spawned")
test.tick(2)

local p = players.get(bot.id)
test.assert_eq(p.gamemode, 2, "parkour sets adventure gamemode")
test.assert_eq(p:get_temp("pk_cp"), 1, "starts at checkpoint 1")

-- Breaking a platform block must be blocked in adventure mode / block.break
test.break_block(bot, { x = 8, y = 11, z = 8 })
test.assert_eq(worlds.main():get_block({ x = 8, y = 11, z = 8 }), "smoothstone", "course block protected")

-- Step onto the gold jump pad at (12, 11, 8)
p:teleport({ x = 11.7, y = 12.0, z = 8.5 }, worlds.main())
test.tick(4)
test.move_bot(bot, { x = 12.3, y = 12.0, z = 8.5 })
test.tick(1)
test.assert(players.get(bot.id):get_temp("pk_last_jumppad") ~= nil, "gold jump pad triggered")

-- Enter Checkpoint #2 region (x: 14..18, y: 12..15, z: 6..10)
p:teleport({ x = 13.7, y = 13.0, z = 8.5 }, worlds.main())
test.tick(4)
test.move_bot(bot, { x = 14.3, y = 13.0, z = 8.5 })
test.tick(1)
test.assert_eq(players.get(bot.id):get_temp("pk_cp"), 2, "checkpoint 2 saved")

-- Test /cp command
test.drain_messages(bot)
test.command(bot, "/cp")
test.assert(has_message(test.drain_messages(bot), "Checkpoint #2"), "/cp teleports to checkpoint 2")

-- Enter Finish region (x: 30..34, y: 12..15, z: 6..10)
p:teleport({ x = 29.7, y = 13.0, z = 8.5 }, worlds.main())
test.tick(4)
test.move_bot(bot, { x = 30.3, y = 13.0, z = 8.5 })
test.tick(1)
test.assert(has_message(test.drain_messages(bot), "Parkour complete"), "finish line announces completion")

-- Test /parkour restart command
test.command(bot, "/parkour")
test.assert(has_message(test.drain_messages(bot), "Parkour run restarted"), "/parkour restarts run")
test.assert_eq(players.get(bot.id):get_temp("pk_cp"), 1, "restart resets checkpoint to 1")
