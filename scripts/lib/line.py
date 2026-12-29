# A line as a home has it, between the computer and the reverse proxy: a rate for each direction
# and a way there and back. Used by scripts/e2e-tunnel.sh.
#
#   python3 line.py PORT TARGET:PORT FILE
#
# FILE is read again all the time: {"up": 4000, "down": 4000, "way": 100}, in kbit/s and ms. 0 or
# nothing is no limit. FILE.now repeats what it says once that is so. Like a router it holds a lot back when more comes than fits: up to 1 MB in
# each direction, all connections together. FILE.log gets a line every half second: the time, the
# bytes that passed up and down, and those held back.
import asyncio
import json
import sys
import time

port, (host, target), conf = int(sys.argv[1]), sys.argv[2].rsplit(":", 1), sys.argv[3]
MOST = 1 << 20
line = {}
free, held, passed = ({"up": 0, "down": 0} for _ in range(3))


async def count():
    with open(conf + ".log", "a", buffering=1) as log:
        while True:
            log.write(json.dumps([round(time.time(), 2), passed["up"], passed["down"], held["up"], held["down"]]) + "\n")
            passed.update(up=0, down=0)
            await asyncio.sleep(0.5)


async def reread():
    global line
    before = None
    while True:
        try:
            with open(conf) as now:
                text = now.read()
            if text != before:
                line, before = json.loads(text), text
                with open(conf + ".now", "w") as told:
                    told.write(text)
        except (OSError, ValueError):
            pass  # half written: the next look has all of it, and FILE.now does not say it yet
        await asyncio.sleep(0.1)


async def pipe(reader, writer, way):
    waiting = asyncio.Queue()

    async def out():
        while True:
            at, data = await waiting.get()
            if data is None:
                break
            if (rest := at - time.monotonic()) > 0:
                await asyncio.sleep(rest)
            held[way] -= len(data)
            passed[way] += len(data)
            writer.write(data)
            await writer.drain()
        writer.close()

    async def into():
        while True:
            while held[way] > MOST:
                await asyncio.sleep(0.005)
            data = await reader.read(4096)
            if not data:
                break
            leaves = max(free[way], time.monotonic())
            if rate := line.get(way, 0):
                leaves += len(data) * 8 / rate / 1000
            free[way] = leaves
            held[way] += len(data)
            await waiting.put((leaves + line.get("way", 0) / 2000, data))

    sender = asyncio.create_task(out())
    try:
        await into()
    except OSError:
        pass
    await waiting.put((0, None))
    try:
        await sender
    except OSError:
        writer.close()
    # What never left does not fill the line for ever.
    while not waiting.empty():
        held[way] -= len(waiting.get_nowait()[1] or b"")


async def take(reader, writer):
    try:
        far_reader, far_writer = await asyncio.open_connection(host, int(target))
    except OSError:
        writer.close()
        return
    await asyncio.gather(pipe(reader, far_writer, "up"), pipe(far_reader, writer, "down"))


async def main():
    tasks = [asyncio.create_task(reread()), asyncio.create_task(count())]
    async with await asyncio.start_server(take, "0.0.0.0", port) as server:
        await asyncio.gather(server.serve_forever(), *tasks)


asyncio.run(main())
