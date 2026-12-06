-- RustCraft Reference Gamemode: SkyBlock
-- Demonstrates void multi-world creation, saving/pasting schematics with markers,
-- chest population, island ownership protection, persistent coins, and a Grid GUI shop.

local ISLAND_SPACING = 256
local ISLAND_Y = 32
local ISLAND_HALF = 48

local SB_WORLD = worlds.create("skyblock_islands", { generator = "void", env = "overworld" })
SB_WORLD:set_rule("pvp", false)
SB_WORLD:set_rule("void_kill_y", 0)

local SKY_PICKAXE = items.create({
    block = "iron_pickaxe",
    name = "&bSky Pickaxe",
    lore = { "&7Forged for SkyBlock pioneers" },
    tag = "sky_pickaxe",
    glint = true,
})

local SHOP_OFFERS = {
    [0] = { id = "cobble", block = "cobblestone", count = 16, cost = 10, label = "16x Cobblestone (10c)" },
    [1] = { id = "sapling", block = "sapling", count = 2, cost = 15, label = "2x Oak Sapling (15c)" },
    [2] = { id = "pickaxe", item = SKY_PICKAXE, count = 1, cost = 50, label = "Sky Pickaxe (50c)" },
}

local function build_island_schematic()
    local tpl = worlds.create("sb_template", { generator = "void", env = "overworld" })
    -- Classic 5x3x5 dirt/grass island
    tpl:fill({ x = 0, y = 30, z = 0 }, { x = 4, y = 31, z = 4 }, "dirt")
    tpl:fill({ x = 0, y = 32, z = 0 }, { x = 4, y = 32, z = 4 }, "grass")
    -- Oak tree on corner
    tpl:fill({ x = 4, y = 33, z = 4 }, { x = 4, y = 35, z = 4 }, "wood")
    tpl:fill({ x = 3, y = 36, z = 3 }, { x = 5, y = 36, z = 5 }, "leaves")
    -- Starter chest
    tpl:set_block({ x = 1, y = 33, z = 2 }, "chest")

    tpl:save_schematic("sb_starter_island", { x = 0, y = 30, z = 0 }, { x = 5, y = 36, z = 5 }, {
        spawn = { x = 2, y = 33, z = 2 },
        chest = { x = 1, y = 33, z = 2 },
    })
    worlds.destroy("sb_template")
end

build_island_schematic()

local function get_coins(player)
    local pstore = store.player(player)
    local c = pstore:get("coins")
    if c == nil then
        c = 100
        pstore:set("coins", c)
    end
    return c
end

local function refresh_sidebar(player)
    local pstore = store.player(player)
    local slot = pstore:get("island_slot") or 0
    local coins = get_coins(player)
    ui.sidebar_set(player, "SKYBLOCK", {
        "Island: #" .. tostring(slot),
        "Coins: " .. tostring(coins),
        "Cmd: /is | /is shop",
    })
end

local function island_origin_for_slot(slot)
    local gx = (slot - 1) % 16
    local gz = math.floor((slot - 1) / 16)
    return { x = gx * ISLAND_SPACING, y = ISLAND_Y, z = gz * ISLAND_SPACING }
end

local function provision_island(player, force_reset)
    local pstore = store.player(player)
    local slot = pstore:get("island_slot")
    local is_new = false
    if not slot then
        local next_slot = (store.global:get("next_island_slot") or 0) + 1
        store.global:set("next_island_slot", next_slot)
        pstore:set("island_slot", next_slot)
        slot = next_slot
        is_new = true
    end

    local origin = island_origin_for_slot(slot)
    if is_new or force_reset then
        SB_WORLD:fill(
            { x = origin.x - 2, y = origin.y - 2, z = origin.z - 2 },
            { x = origin.x + 8, y = origin.y + 8, z = origin.z + 8 },
            "air"
        )
        local pasted = SB_WORLD:paste_schematic("sb_starter_island", origin)
        local chest_pos = (pasted and pasted.markers and pasted.markers.chest)
            or { x = origin.x + 1, y = origin.y + 3, z = origin.z + 2 }
        SB_WORLD:set_chest_slot(chest_pos, 0, { block = "sapling", count = 2 })
        SB_WORLD:set_chest_slot(chest_pos, 1, { block = "cobblestone", count = 8 })
        SB_WORLD:set_chest_slot(chest_pos, 2, { block = "torch", count = 4 })
        local spawn_pt = (pasted and pasted.markers and pasted.markers.spawn)
            or { x = origin.x + 2, y = origin.y + 3, z = origin.z + 2 }
        pstore:set("spawn_x", spawn_pt.x + 0.5)
        pstore:set("spawn_y", spawn_pt.y + 0.5)
        pstore:set("spawn_z", spawn_pt.z + 0.5)
    end

    local spawn_pos = {
        x = pstore:get("spawn_x") or (origin.x + 2.5),
        y = pstore:get("spawn_y") or (origin.y + 3.5),
        z = pstore:get("spawn_z") or (origin.z + 2.5),
    }
    player:set_gamemode("survival")
    player:teleport(spawn_pos, SB_WORLD)
    player:send_title("SKYBLOCK", "Island #" .. tostring(slot), 0.2, 1.5, 0.3)
    refresh_sidebar(player)
    return slot
end

local function open_shop(player)
    ui.open_grid(player, "sb_shop", "SkyBlock Shop", 1, {
        { slot = 0, item = "cobblestone", count = 16 },
        { slot = 1, item = "sapling", count = 2 },
        { slot = 2, item = SKY_PICKAXE, count = 1 },
    })
end

events.on("player.join", function(ev)
    if ev.player then
        get_coins(ev.player)
        refresh_sidebar(ev.player)
    end
end)

events.on("block.break", function(ev)
    local p = ev.player
    if not p or p.world ~= "skyblock_islands" then return end
    local slot = store.player(p):get("island_slot")
    if not slot then
        ev.cancelled = true
        return
    end
    local origin = island_origin_for_slot(slot)
    local dx = math.abs(ev.pos.x - origin.x)
    local dz = math.abs(ev.pos.z - origin.z)
    if dx > ISLAND_HALF or dz > ISLAND_HALF then
        ev.cancelled = true
        p:send_actionbar("You can only build on your own island!", 1.5)
    end
end)

events.on("ui.modal_click", function(ev)
    if ev.modal_id ~= "sb_shop" or not ev.player then return end
    local offer = SHOP_OFFERS[ev.slot]
    if not offer then return end
    local p = ev.player
    local coins = get_coins(p)
    if coins < offer.cost then
        p:send_message("Not enough coins! Need " .. tostring(offer.cost) .. "c.")
        return
    end
    store.player(p):set("coins", coins - offer.cost)
    if offer.item then
        p:give(offer.item, offer.count)
    else
        p:give(offer.block, offer.count)
    end
    p:send_message("Purchased " .. offer.label .. "!")
    p:play_sound("uiclick", 1.0, 1.3)
    refresh_sidebar(p)
    ui.close_modal(p, "sb_shop")
end)

commands.register("is", {
    aliases = { "island" },
    description = "Manage your SkyBlock island (/is, /is reset, /is shop)",
    handler = function(ctx)
        if not ctx.player then return end
        local sub = ctx.args[1] and ctx.args[1]:lower() or ""
        if sub == "shop" then
            open_shop(ctx.player)
        elseif sub == "reset" then
            local slot = provision_island(ctx.player, true)
            ctx.player:send_message("SkyBlock Island #" .. tostring(slot) .. " has been reset!")
        else
            local slot = provision_island(ctx.player, false)
            ctx.player:send_message("Welcome to SkyBlock Island #" .. tostring(slot) .. "!")
        end
    end,
})
