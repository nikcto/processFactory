#!/usr/bin/env python3
"""Black-box API contract checks against a disposable local Rust test server."""
from __future__ import annotations
import argparse
from copy import deepcopy
from concurrent.futures import ThreadPoolExecutor
from decimal import Decimal
import json
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import Request, urlopen
from uuid import uuid4


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--url', default='http://127.0.0.1:58000')
    args = parser.parse_args()
    target = urlsplit(args.url)
    if target.scheme != 'http' or target.hostname not in ('127.0.0.1', 'localhost', '::1') or target.username or target.password or target.path not in ('', '/') or target.query or target.fragment:
        parser.error('Use a disposable loopback HTTP server without credentials or a URL path')
    args.url = args.url.rstrip('/')
    checks = 0

    def request(method, path, body=None, token=None, status=200, headers=None):
        nonlocal checks
        h = {'Content-Type': 'application/json', **(headers or {})}
        if token:
            h['Authorization'] = 'Bearer ' + token
        req = Request(args.url.rstrip('/') + path, data=None if body is None else json.dumps(body, ensure_ascii=False).encode(), headers=h, method=method)
        try:
            response = urlopen(req, timeout=20)
        except HTTPError as error:
            response = error
        raw = response.read()
        value = json.loads(raw) if raw and 'json' in response.headers.get('Content-Type', '') else None
        assert response.status == status, (method, path, response.status, status, value.get('code') if isinstance(value, dict) else None)
        assert response.headers.get('X-Content-Type-Options') == 'nosniff', (path, 'nosniff missing')
        assert response.headers.get('X-Request-ID'), path
        checks += 1
        return value, response.headers

    def bootstrap(code):
        result, headers = request('POST', '/api/teams', {'team_code': code, 'team_title': 'Тестовая команда', 'leader_login': code + '_leader', 'password': 'test-password-123'}, status=201)
        return result, headers

    def update(project):
        return {'expected_version': project['version'], 'name': project['name'], 'schema_version': project['schema_version'], 'active_sheet_id': project['active_sheet_id'], 'compare_baseline_sheet_id': project['compare_baseline_sheet_id'], 'sheets': project['sheets']}

    assert request('GET', '/api/health/live')[0] == {'status': 'ok'}
    assert request('GET', '/api/health/ready')[0]['db'] == 'connected'
    request('GET', '/api/projects', status=401)
    prefix = 'rust_' + uuid4().hex[:12]
    leader, leader_headers = bootstrap(prefix)
    token = leader['access_token']
    assert request('GET', '/api/auth/me', token=token)[0]['role'] == 'leader'
    assert request('GET', '/api/templates', token=token)[0] == {'items': []}
    project, _ = request('POST', '/api/projects', {'name': 'Проверка переноса', 'source': 'empty'}, token, 201)
    base = '/api/projects/' + project['id']
    assert project['schema_version'] == 3 and project['sheets'][0]['schemaVersion'] == 3
    assert request('GET', base, token=token)[0]['id'] == project['id']
    request('GET', '/api/projects?limit=1&offset=0&sort_by=name&sort_order=asc', token=token)
    saved, _ = request('PUT', base, update(project), token)
    assert saved['version'] == 2
    conflict, _ = request('PUT', base, update(project), token, 409)
    assert conflict['code'] == 'VERSION_CONFLICT' and conflict['meta']['server_version'] == 2
    invalid = update(saved)
    invalid['schema_version'] = 4
    request('PUT', base, invalid, token, 422)
    invalid = update(saved)
    invalid['sheets'] = deepcopy(invalid['sheets'])
    invalid['sheets'][0]['hierarchy'] = None
    request('PUT', base, invalid, token, 422)
    # Concurrent updates must produce exactly one OCC winner.
    payload = update(saved)
    def race(_):
        req = Request(args.url + base, data=json.dumps(payload).encode(), headers={'Content-Type': 'application/json', 'Authorization': 'Bearer ' + token}, method='PUT')
        try:
            with urlopen(req, timeout=20) as response:
                return response.status
        except HTTPError as error:
            return error.code
    with ThreadPoolExecutor(max_workers=2) as executor:
        assert sorted(executor.map(race, range(2))) == [200, 409]
    saved = request('GET', base, token=token)[0]
    assert saved['version'] == 3
    foreign, _ = bootstrap(prefix + 'b')
    request('GET', base, token=foreign['access_token'], status=404)
    request('DELETE', base, token=foreign['access_token'], status=404)
    team = leader['user']['team_id']
    invite_path = f'/api/teams/{team}/invites'
    invite = request('POST', invite_path, {'role': 'checker'}, token, 201)[0]
    assert 'invite_code' in invite
    listed = request('GET', invite_path, token=token)[0]
    assert listed['total'] == 1 and 'invite_code' not in listed['items'][0]
    checker = request('POST', '/api/auth/join', {'invite_code': invite['invite_code'], 'login': prefix + '_checker', 'password': 'test-password-123'}, status=201)[0]
    request('PUT', base, update(saved), checker['access_token'], 403)
    request('DELETE', base, token=checker['access_token'], status=403)
    request('POST', '/api/projects', {'name': 'Запрещено', 'source': 'empty'}, checker['access_token'], 403)
    request('DELETE', invite_path + '/' + invite['id'], token=token, status=204)
    branches = ['Люди', 'Оборудование', 'Материалы', 'Методы', 'Среда', 'Измерения']
    analysis = {'whys': ['Почему'], 'rootWhyIndex': -1, 'rootIshikawaBranch': 'Методы', 'ishikawa6M': {key: ('Причина' if key == 'Методы' else '') for key in branches}, 'd3Containment': '', 'd5Action': '', 'targetMetric': 'vpp', 'd8Standardization': ''}
    loss_data = {'sheet_key': saved['active_sheet_id'], 'node_or_edge_id': saved['sheets'][0]['nodes'][1]['id'], 'node_title': 'Операция', 'muda_type': 'Ожидание', 'observation': 'Потеря времени', 'analysis': analysis, 'status': 'draft'}
    loss = request('POST', base + '/losses', loss_data, token, 201)[0]
    assert request('GET', base + '/losses', token=token)[0]['total'] == 1
    loss_update = {k: v for k, v in loss_data.items() if k != 'sheet_key'}
    loss_update['expected_version'] = loss['version']
    edited = request('PUT', base + '/losses/' + loss['id'], loss_update, token)[0]
    request('PUT', base + '/losses/' + loss['id'], loss_update, token, 409)
    assert edited['version'] == 2
    assert request('GET', base, token=token)[0]['version'] == saved['version']
    run = {'sheet_key': saved['active_sheet_id'], 'project_version': saved['version'], 'engine_version': '2.2.0-provisional', 'schema_version': 3, 'input_hash': 'a' * 64, 'input_snapshot': saved['sheets'][0], 'valid_output': '0', 'raw_output': 0, 'vpp_min': None, 'bottleneck_node': None, 'bottleneck_load_pct': None, 'nzp_qty': '99999999999999999999.123456789012345678', 'nzp_rub': '0.00', 'total_cost_rub': '100.00', 'revenue_rub': '0.00', 'profit_rub': '-100.00', 'unit_cost_rub': None, 'division_by_zero': False, 'marks': [], 'summary': {}}
    request('POST', base + '/runs', run, token, 422)
    run['division_by_zero'] = True
    stored = request('POST', base + '/runs', run, token, 201)[0]
    assert Decimal(stored['nzp_qty']) == Decimal(run['nzp_qty'])
    assert stored['input_snapshot'] == run['input_snapshot']
    assert request('GET', base + '/runs', token=token)[0]['total'] == 1
    request('GET', base + '/runs/' + stored['id'], token=token)
    request('PUT', base + '/runs/' + stored['id'], run, token, 405)
    checked = request('POST', base + '/acceptance-check', {'run_id': stored['id'], 'sheet_key': saved['active_sheet_id']}, checker['access_token'], 201)[0]
    assert checked['passed'] is False and checked['criteria']['no_div_zero_ok'] is False
    assert request('GET', base + '/acceptance-checks', token=token)[0]['total'] == 1
    request('DELETE', base + '/losses/' + loss['id'], token=token, status=204)
    request('DELETE', base, token=token, status=204)
    request('GET', base, token=token, status=404)
    # Cookie rotation, CSRF and reuse revocation. Cookies are held in memory only.
    cookie = leader_headers['Set-Cookie'].split(';', 1)[0]
    request('POST', '/api/auth/refresh', headers={'Cookie': cookie}, status=401)
    refreshed, refresh_headers = request('POST', '/api/auth/refresh', headers={'Cookie': cookie, 'X-Requested-With': 'XMLHttpRequest'})
    assert refreshed['user']['id'] == leader['user']['id']
    next_cookie = refresh_headers['Set-Cookie'].split(';', 1)[0]
    request('POST', '/api/auth/refresh', headers={'Cookie': cookie, 'X-Requested-With': 'XMLHttpRequest'}, status=401)
    request('POST', '/api/auth/refresh', headers={'Cookie': next_cookie, 'X-Requested-With': 'XMLHttpRequest'}, status=401)
    request('POST', '/api/auth/logout', status=204)
    print(f'PASS: {checks} HTTP contracts and concurrent OCC update against {args.url}')


if __name__ == '__main__':
    main()
