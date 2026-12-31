"""Round-trip an isolated Alembic 0002 fixture through SQLx and back to FastAPI."""

import asyncio
import os
import shutil
import signal
import socket
import subprocess
import sys
from contextlib import ExitStack, asynccontextmanager, chdir, contextmanager
from datetime import datetime
from decimal import Decimal
from pathlib import Path
from tempfile import mkdtemp
from uuid import uuid4

import httpx
import psycopg
from psycopg import sql

ROOT = Path(__file__).resolve().parents[2]
TARGET = ROOT / 'rust/target'
PORT = int(os.environ.get('PF_ROLLBACK_PORT', '55449'))
if PORT not in (55447, 55449):
    raise ValueError('Only isolated test ports 55447 and 55449 are supported')
BASE = f'postgresql://pf_test@127.0.0.1:{PORT}/'
VPP = '1.123456789012345678'


@contextmanager
def databases():
    prefix = 'pf_rollback_' + uuid4().hex
    created = []
    with psycopg.connect(BASE + 'postgres', autocommit=True) as admin:
        identity = admin.execute(
            'SELECT current_user, host(inet_server_addr()), inet_server_port()'
        ).fetchone()
        if identity != ('pf_test', '127.0.0.1', PORT):
            raise RuntimeError('Unexpected PostgreSQL instance')
        if PORT == 55447 and admin.info.server_version // 10000 != 17:
            raise RuntimeError('Expected PostgreSQL 17 on port 55447')
        print('PostgreSQL:', admin.execute('SHOW server_version').fetchone()[0])
        with ExitStack() as cleanup:
            for suffix in ('_source', '_rust', '_restored'):
                name = prefix + suffix
                identifier = sql.Identifier(name)
                admin.execute(sql.SQL('CREATE DATABASE {} TEMPLATE template0').format(identifier))
                cleanup.callback(admin.execute, sql.SQL('DROP DATABASE {}').format(identifier))
                created.append(name)
            yield created
        print('Dropped:', *created)


def restore(source, destination):
    archive = source + '.dump'
    subprocess.run(['pg_dump', '-w', '-Fc', '-f', archive, BASE + source], check=True)
    subprocess.run(
        ['pg_restore', '-w', '--single-transaction', '-d', BASE + destination, archive], check=True
    )


def rows(database, adopted):
    with psycopg.connect(BASE + database) as conn:
        assert conn.execute('SELECT version_num FROM alembic_version').fetchall() == [('0002',)]
        if adopted:
            migrations = conn.execute('SELECT version, success FROM _sqlx_migrations ORDER BY version')
            assert migrations.fetchall() == [(1, True), (2, True)]
        else:
            assert conn.execute("SELECT to_regclass('_sqlx_migrations')").fetchone() == (None,)
        select = sql.SQL('SELECT to_jsonb(t)::text FROM {} t ORDER BY 1')
        return {
            table: conn.execute(select.format(sql.Identifier(table))).fetchall()
            for table in ('projects', 'project_sheets', 'shift_runs')
        }


@asynccontextmanager
async def service(database, rust=False):
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    addr = f'127.0.0.1:{port}'
    command = [TARGET / 'debug/pf-server'] if rust else [
        sys.executable, '-B', '-m', 'uvicorn', 'app.main:app', '--app-dir', str(ROOT / 'backend'),
        '--host', '127.0.0.1', '--port', str(port), '--log-level', 'warning',
    ]
    proc = await asyncio.create_subprocess_exec(*command, env={
        'PATH': os.environ['PATH'], 'DATABASE_URL': BASE + database, 'PF_SERVER_BIND': addr,
        'AUTH_MODE': 'demo', 'RUN_MIGRATIONS_ON_STARTUP': 'true', 'RATE_LIMIT_ENABLED': 'false',
    })
    try:
        async with httpx.AsyncClient(base_url='http://' + addr, trust_env=False) as client:
            async with asyncio.timeout(20):
                while True:
                    if proc.returncode is not None:
                        raise RuntimeError(f'{command[0]} exited: {proc.returncode}')
                    try:
                        if (await client.get('/api/health/ready')).status_code == 200:
                            break
                    except httpx.ConnectError:
                        pass
                    await asyncio.sleep(0.1)
            yield client
    finally:
        if proc.returncode is None:
            proc.send_signal(signal.SIGINT)
            try:
                await asyncio.wait_for(proc.wait(), 5)
            except TimeoutError:
                proc.kill()
                await proc.wait()


async def seed(client):
    from tests.conftest import bearer, bootstrap
    from tests.test_hierarchy_and_versions import create_import, hierarchy_sheet, put_sheet
    from tests.test_numeric_and_sheet_integrity import fractional_sheet, run_payload

    headers = bearer(await bootstrap(client))
    project = await create_import(client, headers, fractional_sheet())
    path = f"/api/projects/{project['id']}"
    payload = dict(run_payload(project), vpp_min=VPP)
    run = (await client.post(path + '/runs', headers=headers, json=payload)).raise_for_status().json()
    (await client.put(path, headers=headers, json=put_sheet(hierarchy_sheet()))).raise_for_status()
    return path, path + '/runs/' + run['id']


async def read(client, paths):
    from tests.conftest import bearer

    credentials = {'login': 'team1_leader', 'password': 'test-password-123'}
    session = (await client.post('/api/auth/login', json=credentials)).raise_for_status().json()
    project, run = [
        (await client.get(path, headers=bearer(session))).raise_for_status().json(parse_float=Decimal)
        for path in paths
    ]
    assert project['schema_version'] == project['sheets'][0]['schemaVersion'] == 3
    containers = project['sheets'][0]['hierarchy']['containers']
    assert [(c['id'], c['parentContainerId']) for c in containers] == [('P', None), ('C', 'P')]
    assert run['schema_version'] == run['input_snapshot']['schemaVersion'] == 2
    assert run['input_hash'] == 'c' * 64
    for record in (project, run):
        for key in ('created_at', 'updated_at'):
            if key in record:
                record[key] = datetime.fromisoformat(record[key])
    for field, value in [('valid_output', '1.5'), ('nzp_qty', '0.25'), ('vpp_min', VPP)]:
        assert Decimal(run[field]) == Decimal(value), field
    return project, run


def reserve_port():
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        return sock.getsockname()[1]


def ensure_stopped(cluster):
    """Never discard a trial directory until pg_ctl confirms the server is down."""
    if not (cluster / 'PG_VERSION').exists() and not (cluster / 'postmaster.pid').exists():
        return
    ctl = ['pg_ctl', '-D', cluster]
    def status():
        return subprocess.run([*ctl, 'status'], timeout=10, stdout=subprocess.DEVNULL).returncode
    code = status()
    if code == 0:
        subprocess.run([*ctl, '-m', 'fast', '-w', 'stop'], timeout=70, check=True)
        code = status()
    if code != 3:
        raise RuntimeError(f'Uncertain cluster status {code}; keep {cluster} for inspection')


@contextmanager
def trial_directory(prefix):
    work = Path(mkdtemp(dir=TARGET, prefix=prefix))
    try:
        with chdir(work):
            yield
    finally:
        for data in ('restored local data', 'interrupted local data'):
            for base in (work / data, work / data / 'restore.pending'):
                ensure_stopped(base / 'pgdata')
        shutil.rmtree(work)


async def interrupted_restore(cmd, normal, env):
    root = Path.cwd() / 'interrupted local data'
    env = {**env, 'PF_RUST_DATA': str(root)}
    stage = root / 'restore.pending'
    cluster = stage / 'pgdata'
    proc = await asyncio.create_subprocess_exec(*cmd, env=env, start_new_session=True)
    try:
        async with asyncio.timeout(60):
            while not (cluster / 'postmaster.pid').exists():
                if proc.returncode is not None:
                    raise RuntimeError(f'Unexpected exit before Ctrl+C: {proc.returncode}')
                await asyncio.sleep(0.01)
            os.killpg(proc.pid, signal.SIGINT)
            assert await proc.wait() > 0
    finally:
        if proc.returncode is None:
            proc.kill()
            await proc.wait()
    assert stage.is_dir() and not (root / 'pgdata').exists()
    status = subprocess.run(['pg_ctl', '-D', cluster, 'status'], env=env, timeout=10)
    assert status.returncode == 3, 'Interrupted restore left PostgreSQL running'
    assert subprocess.run(normal, env=env, timeout=20).returncode != 0
    print('Interrupted restore: PostgreSQL stopped; incomplete data not published')


async def local_transition(source, paths, expected):
    """Exercise the public launcher with the same trusted Alembic backup, not a live DB."""
    if PORT != 55447:
        raise RuntimeError('The launcher test requires the isolated PostgreSQL 17 fixture')
    archive = Path('model from Alembic.dump')
    Path(source + '.dump').rename(archive)
    pg, http = reserve_port(), reserve_port()
    while pg == http:
        http = reserve_port()
    root = Path.cwd() / 'restored local data'
    env = {
        'PATH': os.environ['PATH'], 'PF_RUST_DATA': str(root),
        'PF_RUST_PG_PORT': str(pg), 'PF_RUST_PORT': str(http),
        'PF_PG_BIN': str(Path(shutil.which('pg_restore')).parent),
    }
    bundle = os.environ.get('PF_TEST_MACOS_BUNDLE')
    if bundle:
        start = Path(bundle).resolve() / 'start.command'
        stop = start.with_name('stop.command')
        run = [start]
    else:
        start, stop = ROOT / 'start-local.sh', ROOT / 'stop-local.sh'
        run = [start, '--no-build']
    restore_cmd = [start, '--restore', archive]
    if os.name == 'posix':
        await interrupted_restore(restore_cmd, run, env)
    subprocess.run(restore_cmd, env=env, check=True, timeout=90)
    # A retry after success must refuse to touch the new data.
    assert subprocess.run(restore_cmd, env=env, timeout=20).returncode != 0
    for attempt in range(2):
        proc = await asyncio.create_subprocess_exec(*run, env=env)
        try:
            async with httpx.AsyncClient(base_url=f'http://localhost:{http}', trust_env=False) as client:
                async with asyncio.timeout(25):
                    while True:
                        if proc.returncode is not None:
                            raise RuntimeError(f'launcher exited: {proc.returncode}')
                        try:
                            if (await client.get('/api/health/ready')).status_code == 200:
                                break
                        except httpx.ConnectError:
                            pass
                        await asyncio.sleep(0.1)
                assert await read(client, paths) == expected
                print(f'Launcher start {attempt + 1}: original project and historical run match')
        finally:
            if proc.returncode is None:
                try:
                    subprocess.run([stop], env=env, check=True, timeout=30)
                finally:
                    if proc.returncode is None:
                        try:
                            await asyncio.wait_for(proc.wait(), 10)
                        except TimeoutError:
                            proc.send_signal(signal.SIGINT)
                            await asyncio.wait_for(proc.wait(), 15)
            assert proc.returncode == 0


async def trial():
    with databases() as (source, candidate, restored):
        os.environ['DATABASE_URL'] = BASE + source
        async with service(source) as client:
            paths = await seed(client)
            expected = await read(client, paths)
        original = rows(source, False)
        restore(source, candidate)
        assert rows(candidate, False) == original
        if os.environ.get('PF_CHECK_LOCAL_RESTORE') == '1':
            await local_transition(source, paths, expected)
        print('Alembic 0002 dump restored: project v3, run v2, VPP', VPP)
        async with service(candidate, rust=True) as client:
            actual = await read(client, paths)
            for obj, ref in zip(actual, expected, strict=True):
                assert obj == ref, [k for k in obj.keys() | ref.keys() if obj.get(k) != ref.get(k)]
        assert rows(candidate, True) == original
        print('Rust adoption: API and rows match, SQLx 1/2')
        restore(candidate, restored)
        assert rows(restored, True) == original
        async with service(restored) as client:
            assert await read(client, paths) == expected
        assert rows(restored, True) == original
        print('FastAPI after second dump/restore: API and rows match')


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions required: run without -O')
    for key in tuple(os.environ):
        if key.startswith('PG'):
            del os.environ[key]
    sys.path.insert(0, str(ROOT / 'backend'))
    prefix = 'pg17-rollback-' if PORT == 55447 else 'rollback-'
    with trial_directory(prefix):
        asyncio.run(trial())
