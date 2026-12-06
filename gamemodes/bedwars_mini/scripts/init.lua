-- RustCraft Reference Gamemode: BedWars Mini
-- Demonstrates template world cloning, teams with friendly-fire off, bed protection/destruction,
-- periodic resource generators, NPC Grid GUI shop, holograms, and full match cleanup.

local LOBBY = worlds.main()

local RED_SPAWN = { x = 4.5, y = 32.0, z = 4.5 }
local BLUE_SPAWN = { x = 24.5, y = 32.0, z = 4.5 }
local RED_BED = { x = 4, y = 32, z = 2 }
local BLUE_BED = { x = 24, y = 32, z = 2 }
local SHOP_POS_RED = { x = 6.5, y = 32.0, z = 4.5 }
local SHOP_POS_BLUE = { x = 22.5, y = 32.0, z = 4.5 }
local GEN_MID_POS = { x = 14.5, y = 32.5, z = 4.5 }

local BW_SWORD = items.create({
    block = "iron_sword",
    name = "&eArena Blade",
    lore = { "&7BedWars Mini shop weapon" },
    tag = "bw_sword",
    glint = true,
})

local match = {
    seq = 0,
    active = false,
    world = nil,
    world_name = nil,
    gen_timer = nil,
    beds = { red = true, blue = true },
    rosters = {}, -- player_id -> "red" | "blue"
}

local function build_template()
    local tpl = worlds.create("bw_template", { generator = "void", env = "overworld" })
    tpl:set_rule("pvp", true)
    tpl:set_rule("void_kill_y", 10)
    tpl:lock_time(true)
    tpl:set_time(60)

    -- Red island
    tpl:fill({ x = 2, y = 31, z = 1 }, { x = 7, y = 31, z = 7 }, "red_wool")
    tpl:set_block(RED_BED, "bed")

    -- Center bridge + gold generator pad
    tpl:fill({ x = 8, y = 31, z = 3 }, { x = 20, y = 31, z = 5 }, "smooth_stone")
    tpl:set_block({ x = 14, y = 31, z = 4 }, "gold_block")

    -- Blue island
    tpl:fill({ x = 21, y = 31, z = 1 }, { x = 26, y = 31, z = 7 }, "blue_wool")
    tpl:set_block(BLUE_BED, "bed")
end

build_template()

teams.create("red", { prefix = "RED", color = "red", friendly_fire = false })
teams.create("blue", { prefix = "BLU", color = "blue", friendly_fire = false })

local function refresh_all_sidebars()
    local red_txt = match.beds.red and "ALIVE" or "BROKEN"
    local blue_txt = match.beds.blue and "ALIVE" or "BROKEN"
    local status = match.active and "LIVE" or "LOBBY"
    for _, p in ipairs(players.all()) do
        ui.sidebar_set(p, "BEDWARS MINI", {
            "State: " .. status,
            "Red Bed: " .. red_txt,
            "Blue Bed: " .. blue_txt,
        })
    end
end

local function assign_team(player, team_id)
    if team_id ~= "red" and team_id ~= "blue" then return false end
    player:set_team(team_id)
    match.rosters[player.id] = team_id
    player:send_message("Joined team " .. team_id:upper() .. "!")
    refresh_all_sidebars()
    return true
end

local function end_match(winner)
    if match.gen_timer then
        task.cancel(match.gen_timer)
        match.gen_timer = nil
    end
    local wname = match.world_name
    match.active = false
    match.world = nil
    match.world_name = nil

    for _, p in ipairs(players.all()) do
        p:teleport({ x = 8.5, y = 5.0, z = 8.5 }, LOBBY)
        if winner then
            p:send_title(winner:upper() .. " WINS!", "Match complete", 0.2, 2.5, 0.5)
        end
    end
    if winner then
        server.broadcast("BedWars Mini winner: " .. winner:upper() .. "!")
        store.global:set("last_winner", winner)
    end
    if wname then
        worlds.destroy(wname)
    end
    refresh_all_sidebars()
end

local function start_match()
    if match.active then
        end_match(nil)
    end
    match.seq = match.seq + 1
    local inst_name = "bw_match_" .. tostring(match.seq)
    local arena = worlds.clone_template("bw_template", inst_name)
    match.world = arena
    match.world_name = inst_name
    match.active = true
    match.beds.red = true
    match.beds.blue = true

    entities.spawn_mob(arena, "humanoid", SHOP_POS_RED, {
        custom_name = "&6Item Shop",
        no_ai = true,
        invulnerable = true,
        tags = { "bw_shop" },
    })
    entities.spawn_mob(arena, "humanoid", SHOP_POS_BLUE, {
        custom_name = "&6Item Shop",
        no_ai = true,
        invulnerable = true,
        tags = { "bw_shop" },
    })
    entities.spawn_hologram(arena, GEN_MID_POS, {
        "&eGold Generator",
        "&7Spawns Gold Ingots",
    })

    local all_p = players.all()
    for i, p in ipairs(all_p) do
        local team_id = match.rosters[p.id]
        if not team_id then
            team_id = (i % 2 == 1) and "red" or "blue"
            assign_team(p, team_id)
        end
        p:clear_inventory()
        p:set_gamemode("survival")
        p:give("iron_ingot", 8)
        p:give("gold_ingot", 4)
        local sp = (team_id == "red") and RED_SPAWN or BLUE_SPAWN
        p:teleport(sp, arena)
        p:send_title("BEDWARS MINI", "Protect your bed!", 0.2, 2.0, 0.4)
    end

    match.gen_timer = task.every(2.0, function()
        if not match.active or not match.world then return end
        for _, p in ipairs(players.all()) do
            if p.world == match.world_name then
                p:give("iron_ingot", 2)
            end
        end
    end)
    refresh_all_sidebars()
    return inst_name
end

local function open_bw_shop(player)
    ui.open_grid(player, "bw_shop", "BedWars Shop", 1, {
        { slot = 0, item = "white_wool", count = 16 },
        { slot = 1, item = BW_SWORD, count = 1 },
    })
end

events.on("player.join", function(ev)
    if ev.player then
        refresh_all_sidebars()
    end
end)

events.on("entity.interact", function(ev)
    if ev.entity and ev.entity:has_tag("bw_shop") and ev.player then
        ev.cancelled = true
        open_bw_shop(ev.player)
    end
end)

events.on("ui.modal_click", function(ev)
    if ev.modal_id ~= "bw_shop" or not ev.player then return end
    local p = ev.player
    if ev.slot == 0 then
        if p:count_item("iron_ingot") >= 4 then
            p:take("iron_ingot", 4)
            local wool = (match.rosters[p.id] == "red") and "red_wool" or "blue_wool"
            p:give(wool, 16)
            p:send_message("Bought 16x Wool!")
            ui.close_modal(p, "bw_shop")
        else
            p:send_message("Need 4 Iron Ingots for Wool!")
        end
    elseif ev.slot == 1 then
        if p:count_item("gold_ingot") >= 4 then
            p:take("gold_ingot", 4)
            p:give(BW_SWORD, 1)
            p:send_message("Bought Arena Blade!")
            ui.close_modal(p, "bw_shop")
        else
            p:send_message("Need 4 Gold Ingots for Arena Blade!")
        end
    end
end)

events.on("block.break", function(ev)
    if not match.active or not ev.player then return end
    if ev.player.world ~= match.world_name then return end
    if ev.block ~= "bed" then return end

    local p = ev.player
    local my_team = match.rosters[p.id]
    local is_red_bed = (ev.pos.x == RED_BED.x and ev.pos.y == RED_BED.y and ev.pos.z == RED_BED.z)
    local is_blue_bed = (ev.pos.x == BLUE_BED.x and ev.pos.y == BLUE_BED.y and ev.pos.z == BLUE_BED.z)

    if is_red_bed and my_team == "red" then
        ev.cancelled = true
        p:send_message("You cannot break your own bed!")
        return
    end
    if is_blue_bed and my_team == "blue" then
        ev.cancelled = true
        p:send_message("You cannot break your own bed!")
        return
    end

    if is_red_bed and match.beds.red then
        match.beds.red = false
        server.broadcast("RED BED DESTROYED by " .. p.name .. "!")
        store.global:set("red_bed_broken", true)
        refresh_all_sidebars()
    elseif is_blue_bed and match.beds.blue then
        match.beds.blue = false
        server.broadcast("BLUE BED DESTROYED by " .. p.name .. "!")
        store.global:set("blue_bed_broken", true)
        refresh_all_sidebars()
    end
end)

commands.register("bw", {
    description = "BedWars Mini controls (/bw join <red|blue>, /bw start, /bw end)",
    handler = function(ctx)
        local sub = ctx.args[1] and ctx.args[1]:lower() or ""
        if sub == "join" and ctx.player then
            local t = ctx.args[2] and ctx.args[2]:lower() or "red"
            if not assign_team(ctx.player, t) then
                ctx.player:send_message("Usage: /bw join <red|blue>")
            end
        elseif sub == "start" then
            local name = start_match()
            if ctx.player then
                ctx.player:send_message("BedWars match started in " .. name .. "!")
            end
        elseif sub == "end" then
            local winner = ctx.args[2] and ctx.args[2]:lower() or nil
            end_match(winner)
        elseif ctx.player then
            ctx.player:send_message("Usage: /bw <join red|blue | start | end [winner]>")
        end
    end,
})
