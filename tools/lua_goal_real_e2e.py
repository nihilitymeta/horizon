#!/usr/bin/env python3
"""Measure declared Lua goals in a real dedicated world and exercise goal replacement (#70, #39)."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lab  # noqa: E402
from server_bench import DONE, Server  # noqa: E402

EXE = '.exe' if os.name == 'nt' else ''
COUNT = 114
PROPERTIES = {
    'online-mode': 'false',
    'white-list': 'false',
    'level-name': 'LuaGoalRealE2E',
    'level-seed': '70',
    'level-type': 'minecraft\\:flat',
    'generate-structures': 'false',
    'gamemode': 'creative',
    'force-gamemode': 'true',
    'difficulty': 'peaceful',
    'spawn-protection': '0',
    'view-distance': '10',
    'simulation-distance': '10',
}


class Failed(Exception):
    pass


def write_mod(root, goals, behavior=False):
    mod = root / ('lua_goal_behavior' if behavior else f'lua_goal_perf_{goals}')
    mod.mkdir(parents=True)
    mod_id = mod.name
    powers = 'powers = ["world"]\n' if behavior else ''
    (mod / 'horizon-mod.toml').write_text(
        f'id = "{mod_id}"\nname = "Lua goal real-world probe"\nversion = "1.0.0"\n'
        f'api = "0.2"\nside = "server"\ncapabilities = ["registries"]\n'
        f'[lua]\nentries = ["main.luau"]\n{powers}')
    if behavior:
        source = f'''
local removed = {{}}
local origins = {{}}
local ticks = 0
horizon.entity_part("minecraft:cow", {{ goals = {{
    {{
        name = "{mod_id}:move_and_remove",
        priority = 0,
        flags = {{"move", "look"}},
        can_use = function(e)
            local id = e.mob:entity():id()
            if removed[id] == nil then
                removed[id] = e.mob:remove_goal("stroll")
                horizon.log("lua_goal_behavior remove stroll=" .. tostring(removed[id])
                    .. " entity=" .. tostring(id))
            end
            return true
        end,
        can_continue = function(e) return true end,
        start = function(e)
            local entity = e.mob:entity()
            local id = entity:id()
            local p = entity:position()
            origins[id] = p
            e.ctx:move_to(p.x + 8, p.y, p.z, 1.0)
            e.ctx:look_at(p.x + 8, p.y + 1, p.z)
            horizon.log("lua_goal_behavior start entity=" .. tostring(id)
                .. " x=" .. tostring(p.x) .. " y=" .. tostring(p.y) .. " z=" .. tostring(p.z))
        end,
        tick = function(e)
            local id = e.mob:entity():id()
            local p = origins[id]
            if p ~= nil then
                e.ctx:move_to(p.x + 8, p.y, p.z, 1.0)
                e.ctx:look_at(p.x + 8, p.y + 1, p.z)
            end
            ticks += 1
            if ticks % 20 == 0 then
                local now = e.mob:entity():position()
                horizon.log("lua_goal_behavior ticks=" .. tostring(ticks)
                    .. " x=" .. tostring(now.x) .. " z=" .. tostring(now.z))
            end
        end,
    }},
}} }})
'''
    else:
        specs = []
        for i in range(goals):
            specs.append(
                f'{{name = "{mod_id}:empty_{i}", priority = {10 + i}, '
                'can_use = function(e) calls += 1 return false end}')
        source = f'''
local calls = 0
local ticks = 0
horizon.entity_part("minecraft:cow", {{ goals = {{ {", ".join(specs)} }} }})
horizon.on("level_tick_post", function(e)
    ticks += 1
    if ticks % 20 == 0 then
        horizon.log("lua_goal_perf calls=" .. tostring(calls) .. " ticks=" .. tostring(ticks))
        calls = 0
    end
end)
'''
    (mod / 'main.luau').write_text(source.lstrip())
    return mod


def perf_rows(bins, capture, op):
    done = subprocess.run(
        [bins / f'horizon-perf{EXE}', 'query', op, capture],
        capture_output=True, text=True, timeout=60)
    if done.returncode:
        raise Failed(done.stderr or done.stdout)
    reply = json.loads(done.stdout)
    if not reply.get('ok'):
        raise Failed(f'horizon-perf query {op}: {reply.get("error")}')
    return reply['rows']


def new_capture(server, folder, seconds):
    before = set((folder / 'reports').glob('*.hzperf'))
    line = server.count()
    server.console(f'horizon-report {seconds} --timeline --no-samples')
    deadline = time.time() + seconds + 90
    while time.time() < deadline:
        made = set((folder / 'reports').glob('*.hzperf')) - before
        if made:
            path = max(made, key=lambda p: p.stat().st_mtime)
            return path, server.since(line)
        if server.process.poll() is not None:
            raise Failed('server exited during capture')
        time.sleep(0.2)
    raise Failed('no performance capture was saved:\n' + '\n'.join(server.since(line)[-30:]))


def setup_server(bins, scratch, out, mod=None, grant=False):
    folder = scratch / 'server'
    folder.mkdir(parents=True)
    (folder / 'server.properties').write_text(''.join(f'{k}={v}\n' for k, v in PROPERTIES.items()))
    (folder / 'eula.txt').write_text('eula=true\n')
    if grant:
        (folder / 'horizon-mods.txt').write_text(
            'mod.lua_goal_behavior:true\npower.lua_goal_behavior.world:true\n')
    command = [
        bins / f'event-horizon{EXE}', '--resources', lab.RESOURCES, '--dedicated', '--nogui',
    ]
    if mod is not None:
        command += ['--dev-mod', mod]
    server = Server(command, folder, out / 'server.log')
    server.wait_for(DONE, 300)
    for command_line in (
        'gamerule doMobSpawning false',
        'gamerule doWeatherCycle false',
        'gamerule doDaylightCycle false',
        'time set noon',
        'weather clear',
    ):
        server.console(command_line)
    return server, folder


def positions(layout):
    if layout == 'spread':
        return [((i % 11 - 5) * 9, (i // 11 - 5) * 9) for i in range(COUNT)]
    # Twenty-five spots in a four-block square: crowded, without putting all 114 at one coordinate.
    return [((i % 5 - 2) * 0.8, ((i // 5) % 5 - 2) * 0.8) for i in range(COUNT)]


def run_perf_scenario(bins, root, out, goals, layout, runs, seconds):
    name = f'goals-{goals}-{layout}'
    scratch = root / name
    scratch.mkdir()
    scenario_out = out / name
    scenario_out.mkdir()
    mod = write_mod(scratch, goals) if goals else None
    server, folder = setup_server(bins, scratch, scenario_out, mod)
    try:
        for x, z in positions(layout):
            server.console(
                f'summon minecraft:cow {x:.1f} -59 {z:.1f} '
                '{PersistenceRequired:1b,Tags:["lua_goal_perf"]}')
        # Keep the layouts fixed while retaining a live AI and its selector.
        server.console(
            'attribute @e[type=minecraft:cow,tag=lua_goal_perf] '
            'minecraft:movement_speed base set 0')
        time.sleep(8)
        result = {'scenario': name, 'goals': goals, 'layout': layout, 'captures': []}
        for run in range(runs):
            capture, lines = new_capture(server, folder, seconds)
            target = scenario_out / f'run-{run + 1}.hzperf'
            shutil.copy2(capture, target)
            spans = perf_rows(bins, capture, 'spans')
            selected = {
                row['name']: row['values'][0]
                for row in spans
                if row['name'] == 'creature_loop'
                or 'tick' in row['name'].lower()
                or 'level' in row['name'].lower()
            }
            world = perf_rows(bins, capture, 'world')
            call_counts = [
                int(match.group(1))
                for line in lines
                if (match := re.search(r'lua_goal_perf calls=(\d+)', line))
            ]
            result['captures'].append({
                'file': target.name,
                'spans_ms_per_tick': selected,
                'world': world,
                'lua_calls_per_20_ticks': call_counts,
            })
        return result
    finally:
        server.stop()


def run_behavior(bins, root, out):
    scratch = root / 'behavior'
    scratch.mkdir()
    scenario_out = out / 'behavior'
    scenario_out.mkdir()
    mod = write_mod(scratch, 1, behavior=True)
    server, _ = setup_server(bins, scratch, scenario_out, mod, grant=True)
    try:
        server.console(
            'summon minecraft:cow 0 -59 0 '
            '{PersistenceRequired:1b,Tags:["lua_goal_subject"]}')
        time.sleep(1)
        mark = server.count()
        server.console('data get entity @e[type=minecraft:cow,tag=lua_goal_subject,limit=1] Pos')
        time.sleep(8)
        server.console('data get entity @e[type=minecraft:cow,tag=lua_goal_subject,limit=1] Pos')
        time.sleep(1)
        lines = server.since(mark)
        result = {
            'scenario': 'behavior',
            'evidence': [
                line for line in lines
                if 'lua_goal_behavior' in line
                or 'following entity data' in line
                or 'Pos' in line and 'lua_goal_subject' in line
            ],
        }
        return result
    finally:
        server.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bin-dir', default=str(lab.ROOT / 'target/release'))
    parser.add_argument('--out', default=str(lab.LOCAL / 'lua-goal-real-e2e'))
    parser.add_argument('--runs', type=int, default=3)
    parser.add_argument('--seconds', type=int, default=5)
    parser.add_argument(
        '--scenario', action='append',
        choices=['goals-0-clumped', 'goals-0-spread', 'goals-1-clumped', 'goals-1-spread',
                 'goals-8-clumped', 'goals-8-spread', 'behavior'],
        help='run only this scenario (repeatable)')
    args = parser.parse_args()
    bins, out = Path(args.bin_dir).resolve(), Path(args.out).resolve()
    for binary in ('event-horizon', 'horizon-perf'):
        if not (bins / f'{binary}{EXE}').is_file():
            missing = bins / f'{binary}{EXE}'
            hint = (
                'cargo build --profile fast -p event-horizon -p horizon-client-lib'
                if binary == 'event-horizon'
                else f'build {binary}'
            )
            sys.exit(f'missing {missing}: {hint}')
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    wanted = args.scenario or [
        'goals-0-clumped', 'goals-0-spread', 'goals-1-clumped', 'goals-1-spread',
        'goals-8-clumped', 'goals-8-spread', 'behavior',
    ]
    results = []
    with lab.temp_folder('lua-goal-real-e2e-') as temp:
        root = Path(temp)
        try:
            for scenario in wanted:
                print(f'run {scenario}', flush=True)
                if scenario == 'behavior':
                    result = run_behavior(bins, root, out)
                else:
                    match = re.fullmatch(r'goals-(\d+)-(clumped|spread)', scenario)
                    result = run_perf_scenario(
                        bins, root, out, int(match.group(1)), match.group(2),
                        args.runs, args.seconds)
                results.append(result)
                (out / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
        except (Failed, RuntimeError, subprocess.SubprocessError) as e:
            sys.exit(f'lua_goal_real_e2e failed (artifacts in {out}): {e}')
    print(json.dumps(results, indent=2))


if __name__ == '__main__':
    main()
