-- RustCraft Reference Gamemode: Parkour
-- Demonstrates regions, player.move_block jump pads, temp state, persistent best times,
-- holograms, sidebar HUD, titles/actionbars, and custom commands.

local MAIN = worlds.main()

local CHECKPOINTS = {
    {
        id = "pk_cp_1",
        idx = 1,
        min = { x = 6, y = 12, z = 6 },
        max = { x = 10, y = 15, z = 10 },
        spawn = { x = 8.5, y = 13.0, z = 8.5 },
    },
    {
        id = "pk_cp_2",
        idx = 2,
        min = { x = 14, y = 12, z = 6 },
        max = { x = 18, y = 15, z = 10 },
        spawn = { x = 16.5, y = 13.0, z = 8.5 },
    },
    {
        id = "pk_cp_3",
        idx = 3,
        min = { x = 22, y = 12, z = 6 },
        max = { x = 26, y = 15, z = 10 },
        spawn = { x = 24.5, y = 13.0, z = 8.5 },
    },
}

local FINISH_REGION = {
    id = "pk_finish",
    min = { x = 30, y = 12, z = 6 },
    max = { x = 34, y = 15, z = 10 },
}

local function build_course()
    -- Clear course corridor and build clean platforms
    MAIN:fill({ x = 5, y = 12, z = 5 }, { x = 35, y = 17, z = 11 }, "air")
    -- Checkpoint platforms
    MAIN:fill({ x = 6, y = 11, z = 6 }, { x = 10, y = 11, z = 10 }, "smooth_stone")
    MAIN:fill({ x = 14, y = 11, z = 6 }, { x = 18, y = 11, z = 10 }, "smooth_stone")
    MAIN:fill({ x = 22, y = 11, z = 6 }, { x = 26, y = 11, z = 10 }, "smooth_stone")
    MAIN:fill({ x = 30, y = 11, z = 6 }, { x = 34, y = 11, z = 10 }, "emerald_block")

    -- Stepping pads + gold jump pad at (12, 11, 8)
    MAIN:set_block({ x = 12, y = 11, z = 8 }, "gold_block")
    MAIN:set_block({ x = 20, y = 11, z = 8 }, "bricks")
    MAIN:set_block({ x = 28, y = 11, z = 8 }, "bricks")

    for _, cp in ipairs(CHECKPOINTS) do
        regions.define_box(cp.id, MAIN, cp.min, cp.max, { pvp = false, build = false })
    end
    regions.define_box(FINISH_REGION.id, MAIN, FINISH_REGION.min, FINISH_REGION.max, { pvp = false, build = false })

    entities.spawn_hologram(MAIN, { x = 8.5, y = 15.2, z = 8.5 }, {
        "&eRustCraft Parkour",
        "&7Reach the Emerald Finish!",
    })
    MAIN:set_rule("pvp", false)
    MAIN:set_rule("fall_damage", false)
end

local function refresh_sidebar(player)
    local cp_idx = player:get_temp("pk_cp") or 1
    local best = store.player(player):get("best_time")
    local best_txt = best and string.format("%.2fs", best) or "--"
    ui.sidebar_set(player, "PARKOUR", {
        "Checkpoint: " .. tostring(cp_idx) .. "/" .. tostring(#CHECKPOINTS),
        "Best Time: " .. best_txt,
        "Cmd: /cp | /parkour",
    })
end

local function start_run(player)
    local start = CHECKPOINTS[1].spawn
    player:set_gamemode("adventure")
    player:set_temp("pk_cp", 1)
    player:set_temp("pk_start", server.sim_time())
    player:set_temp("pk_finished", false)
    player:teleport(start, MAIN)
    player:send_title("PARKOUR", "Run started!", 0.2, 1.5, 0.3)
    refresh_sidebar(player)
end

build_course()

events.on("player.join", function(ev)
    if ev.player then
        start_run(ev.player)
    end
end)

events.on("block.break", function(ev)
    if ev.player and ev.player.gamemode ~= 1 then
        ev.cancelled = true
    end
end)

events.on("player.region_enter", function(ev)
    local p = ev.player
    if not p then return end

    local cp_str = ev.region_id:match("^pk_cp_(%d+)$")
    if cp_str then
        local idx = tonumber(cp_str)
        local cur = p:get_temp("pk_cp") or 1
        if idx and idx > cur then
            p:set_temp("pk_cp", idx)
            p:send_actionbar("Checkpoint #" .. tostring(idx) .. " reached!", 2.0)
            p:play_sound("uiclick", 1.0, 1.4)
            MAIN:spawn_particles("sparkle", p.x, p.y + 1.0, p.z, 16, 0.5, { 80, 240, 120 })
            refresh_sidebar(p)
        end
        return
    end

    if ev.region_id == FINISH_REGION.id and not p:get_temp("pk_finished") then
        p:set_temp("pk_finished", true)
        local started = p:get_temp("pk_start") or server.sim_time()
        local elapsed = math.max(0.05, server.sim_time() - started)
        local pstore = store.player(p)
        local prev_best = pstore:get("best_time")
        local is_record = (prev_best == nil) or (elapsed < prev_best)
        if is_record then
            pstore:set("best_time", elapsed)
        end
        local completions = (pstore:get("completions") or 0) + 1
        pstore:set("completions", completions)

        p:send_title("FINISH!", string.format("Time: %.2fs", elapsed), 0.2, 2.5, 0.5)
        p:send_message(string.format("Parkour complete in %.2fs! (Total runs: %d)", elapsed, completions))
        MAIN:spawn_particles("flame", p.x, p.y + 1.2, p.z, 24, 0.6, { 255, 220, 40 })
        refresh_sidebar(p)
    end
end)

events.on("player.move_block", function(ev)
    local p = ev.player
    if not p or not ev.to then return end

    -- Fall reset below y = 6
    if ev.to.y < 6 then
        local idx = p:get_temp("pk_cp") or 1
        local cp = CHECKPOINTS[idx] or CHECKPOINTS[1]
        p:teleport(cp.spawn, MAIN)
        p:send_actionbar("Returned to Checkpoint #" .. tostring(idx), 1.5)
        return
    end

    -- Jump pad on gold_block
    local below = { x = ev.to.x, y = ev.to.y - 1, z = ev.to.z }
    if MAIN:get_block(below) == "goldblock" then
        p:set_velocity(0.0, 12.5, 0.0)
        p:play_sound("uiclick", 1.0, 1.8)
        p:set_temp("pk_last_jumppad", server.tick())
    end
end)

commands.register("checkpoint", {
    aliases = { "cp" },
    description = "Teleport back to your current parkour checkpoint",
    handler = function(ctx)
        if not ctx.player then return end
        local idx = ctx.player:get_temp("pk_cp") or 1
        local cp = CHECKPOINTS[idx] or CHECKPOINTS[1]
        ctx.player:teleport(cp.spawn, MAIN)
        ctx.player:send_message("Teleported to Checkpoint #" .. tostring(idx))
    end,
})

commands.register("parkour", {
    description = "Restart the parkour course from the beginning",
    handler = function(ctx)
        if not ctx.player then return end
        start_run(ctx.player)
        ctx.player:send_message("Parkour run restarted!")
    end,
})
