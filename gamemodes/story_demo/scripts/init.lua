-- RustCraft Reference Gamemode: Story Demo ("Crypt of Rust")
-- Demonstrates humanoid NPCs, coroutine-driven branching dialogs (ui.open_dialog + task.wait_dialog),
-- scripted world mutations (lightning, gate opening, particles), boss spawning with BossBar,
-- custom reward items, and persistent story progress in store.player.

local MAIN = worlds.main()

local GATE_MIN = { x = 14, y = 5, z = 7 }
local GATE_MAX = { x = 14, y = 7, z = 9 }
local NPC_POS = { x = 10.0, y = 5.0, z = 8.5 }
local BOSS_POS = { x = 18.5, y = 5.0, z = 8.5 }

local RUNEBLADE = items.create({
    block = "diamond_sword",
    name = "&dRuneblade of Valen",
    lore = { "&7Blessed to vanquish the Crypt Guardian" },
    tag = "valen_runeblade",
    glint = true,
})

local active_boss_id = nil
local boss_bar_id = "crypt_boss_bar"

local function build_crypt_gate()
    -- Stone frame & closed cobblestone gate
    MAIN:fill({ x = 14, y = 5, z = 6 }, { x = 14, y = 8, z = 10 }, "smooth_stone")
    MAIN:fill(GATE_MIN, GATE_MAX, "cobblestone")
    -- Chamber floor behind the gate
    MAIN:fill({ x = 15, y = 4, z = 6 }, { x = 22, y = 4, z = 10 }, "smooth_stone")
    MAIN:fill({ x = 15, y = 5, z = 6 }, { x = 22, y = 8, z = 10 }, "air")
end

local function spawn_archmage()
    local existing = entities.by_tag("npc_archmage")
    if #existing > 0 then
        return existing[1]
    end
    local npc = entities.spawn_mob(MAIN, "humanoid", NPC_POS, {
        custom_name = "&bArchmage Valen",
        no_ai = true,
        invulnerable = true,
        tags = { "npc_archmage" },
    })
    entities.spawn_hologram(MAIN, { x = NPC_POS.x, y = NPC_POS.y + 2.4, z = NPC_POS.z }, {
        "&bArchmage Valen",
        "&7Right-click to speak",
    })
    return npc
end

build_crypt_gate()
spawn_archmage()

local function open_crypt_and_spawn_boss(player)
    local pstore = store.player(player)
    pstore:set("crypt_opened", true)
    player:send_title("CHAPTER I", "The Crypt of Rust", 0.2, 2.0, 0.4)
    player:give(RUNEBLADE, 1)

    MAIN:strike_lightning({ x = 14.5, y = 6.0, z = 8.5 })
    task.wait(0.2)
    MAIN:fill(GATE_MIN, GATE_MAX, "air")
    MAIN:spawn_particles("flame", 14.5, 6.0, 8.5, 28, 0.9, { 180, 90, 255 })

    local boss = entities.spawn_mob(MAIN, "zombie", BOSS_POS, {
        custom_name = "&cCrypt Guardian",
        max_health = 60,
        tags = { "crypt_boss" },
    })
    active_boss_id = boss.id
    ui.bossbar_show(player, boss_bar_id, "Crypt Guardian", 1.0, { 210, 45, 70 })
    player:send_message("The stone gate shatters! Defeat the Crypt Guardian!")
end

events.on("entity.interact", function(ev)
    if not ev.entity or not ev.entity:has_tag("npc_archmage") or not ev.player then return end
    ev.cancelled = true
    local p = ev.player
    local pstore = store.player(p)

    if pstore:get("crypt_cleared") then
        ui.open_dialog(p, "valen_victory", "Archmage Valen", "Peace has returned to the Crypt. Thank you, hero!", {
            { id = "ok", label = "Farewell." },
        })
        return
    end

    if pstore:get("crypt_opened") then
        ui.open_dialog(p, "valen_active", "Archmage Valen", "The Crypt Gate stands open. Vanquish the Guardian!", {
            { id = "ok", label = "Onward!" },
        })
        return
    end

    task.spawn(function()
        ui.open_dialog(
            p,
            "valen_intro",
            "Archmage Valen",
            "The ancient Crypt of Rust awakens. Will you unseal the gate?",
            {
                { id = "accept", label = "Unseal the gate, I am ready." },
                { id = "later", label = "I need more time." },
            }
        )
        local choice = task.wait_dialog(p, "valen_intro", 30.0)
        if choice == "accept" then
            open_crypt_and_spawn_boss(p)
        else
            p:send_message("Archmage Valen: Return whenever you are prepared.")
        end
    end)
end)

events.on("entity.death", function(ev)
    if not active_boss_id or ev.entity_id ~= active_boss_id then return end
    active_boss_id = nil
    ui.bossbar_hide(boss_bar_id)
    for _, p in ipairs(players.all()) do
        store.player(p):set("crypt_cleared", true)
        p:send_title("VICTORY!", "Crypt Guardian Defeated", 0.2, 2.5, 0.5)
        p:send_message("Quest complete: The Crypt of Rust has been cleared!")
    end
end)

commands.register("story", {
    description = "Story Demo controls (/story status | /story reset)",
    handler = function(ctx)
        if not ctx.player then return end
        local p = ctx.player
        local sub = ctx.args[1] and ctx.args[1]:lower() or "status"
        if sub == "reset" then
            store.player(p):delete("crypt_opened")
            store.player(p):delete("crypt_cleared")
            ui.bossbar_hide(boss_bar_id)
            if active_boss_id then
                local b = entities.get(active_boss_id)
                if b then b:remove() end
                active_boss_id = nil
            end
            build_crypt_gate()
            p:send_message("Story Demo progress reset and Crypt Gate sealed.")
        else
            local opened = store.player(p):get("crypt_opened") and "yes" or "no"
            local cleared = store.player(p):get("crypt_cleared") and "yes" or "no"
            p:send_message("Story status: gate_opened=" .. opened .. ", crypt_cleared=" .. cleared)
        end
    end,
})
