| workload | cell | backend | mean | p99 | n | peak RSS | disk | vs RocksDB | checks |
|---|---|---|---|---|---|---|---|---|---|
| point_get | `point_get__keys=10000` | rocksdb | 7541 ns/read | 7891 | 15 | 67 MB | 1 MB | baseline | PASS |
| point_get | `point_get__keys=10000` | postgres | 107140 ns/read | 109951 | 15 | 23 MB | 10 MB | 14.2x slower | PASS |
| point_get | `point_get__keys=10000` | sangstore | 507.5 ns/read | 543.2 | 15 | 25 MB | 1 MB | 14.9x faster | PASS |
| point_get | `point_get__keys=1000000` | rocksdb | 8744 ns/read | 8889 | 15 | 385 MB | 135 MB | baseline | PASS |
| point_get | `point_get__keys=1000000` | postgres | 112223 ns/read | 117984 | 15 | 182 MB | 234 MB | 12.8x slower | PASS |
| point_get | `point_get__keys=1000000` | sangstore | 1335 ns/read | 1551 | 15 | 560 MB | 141 MB | 6.5x faster | PASS |
| range_scan | `range_scan__keys_per_scan=10000__forward` | rocksdb | 208.4 ns/key | 215.9 | 15 | 93 MB | 14 MB | baseline | PASS |
| range_scan | `range_scan__keys_per_scan=10000__forward` | postgres | 999.4 ns/key | 1048 | 15 | 36 MB | 31 MB | 4.8x slower | PASS |
| range_scan | `range_scan__keys_per_scan=10000__forward` | sangstore | 190.8 ns/key | 209.0 | 15 | 71 MB | 14 MB | 1.1x faster | PASS |
| range_scan | `range_scan__keys_per_scan=10000__reverse` | rocksdb | 525.4 ns/key | 574.7 | 15 | 93 MB | 14 MB | baseline | PASS |
| range_scan | `range_scan__keys_per_scan=10000__reverse` | postgres | 1312 ns/key | 1439 | 15 | 36 MB | 31 MB | 2.5x slower | PASS |
| range_scan | `range_scan__keys_per_scan=10000__reverse` | sangstore | 165.4 ns/key | 211.4 | 15 | 71 MB | 14 MB | 3.2x faster | PASS |
| range_scan | `range_scan__keys_per_scan=100__forward` | rocksdb | 456.8 ns/key | 593.4 | 15 | 92 MB | 14 MB | baseline | PASS |
| range_scan | `range_scan__keys_per_scan=100__forward` | postgres | 4277 ns/key | 5326 | 15 | 35 MB | 31 MB | 9.4x slower | PASS |
| range_scan | `range_scan__keys_per_scan=100__forward` | sangstore | 175.6 ns/key | 235.1 | 15 | 70 MB | 14 MB | 2.6x faster | PASS |
| range_scan | `range_scan__keys_per_scan=100__reverse` | rocksdb | 755.7 ns/key | 912.4 | 15 | 93 MB | 14 MB | baseline | PASS |
| range_scan | `range_scan__keys_per_scan=100__reverse` | postgres | 3790 ns/key | 5144 | 15 | 35 MB | 31 MB | 5.0x slower | PASS |
| range_scan | `range_scan__keys_per_scan=100__reverse` | sangstore | 211.9 ns/key | 298.0 | 15 | 70 MB | 14 MB | 3.6x faster | PASS |
| small_txn | `small_txn__keys_per_commit=1` | rocksdb | 20304 ns/commit | 21811 | 15 | 66 MB | 2 MB | baseline | PASS |
| small_txn | `small_txn__keys_per_commit=1` | postgres | 1573018 ns/commit | 1669593 | 15 | 22 MB | 10 MB | 77.5x slower | PASS |
| small_txn | `small_txn__keys_per_commit=1` | sangstore | 3324 ns/commit | 3406 | 15 | 24 MB | 2 MB | 6.1x faster | PASS |
| small_txn | `small_txn__keys_per_commit=10` | rocksdb | 45391 ns/commit | 63400 | 15 | 69 MB | 4 MB | baseline | PASS |
| small_txn | `small_txn__keys_per_commit=10` | postgres | 1602753 ns/commit | 1788431 | 15 | 23 MB | 12 MB | 35.3x slower | PASS |
| small_txn | `small_txn__keys_per_commit=10` | sangstore | 13194 ns/commit | 15121 | 15 | 27 MB | 4 MB | 3.4x faster | PASS |
| depot_commit | `depot_commit__pages=1__compressible` | rocksdb | 0.041 ms/commit | 0.063 | 15 | 60 MB | 0 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=1__compressible` | postgres | 1.923 ms/commit | 2.320 | 15 | 17 MB | 8 MB | 46.3x slower | PASS |
| depot_commit | `depot_commit__pages=1__compressible` | sangstore | 0.014 ms/commit | 0.030 | 15 | 16 MB | 0 MB | 3.1x faster | PASS |
| depot_commit | `depot_commit__pages=1__random` | rocksdb | 0.056 ms/commit | 0.076 | 15 | 60 MB | 0 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=1__random` | postgres | 1.907 ms/commit | 2.008 | 15 | 18 MB | 8 MB | 34.3x slower | PASS |
| depot_commit | `depot_commit__pages=1__random` | sangstore | 0.037 ms/commit | 0.111 | 15 | 16 MB | 0 MB | 1.5x faster | PASS |
| depot_commit | `depot_commit__pages=320__compressible` | rocksdb | 1.443 ms/commit | 1.497 | 15 | 67 MB | 4 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=320__compressible` | postgres | 6.016 ms/commit | 6.383 | 15 | 21 MB | 9 MB | 4.2x slower | PASS |
| depot_commit | `depot_commit__pages=320__compressible` | sangstore | 1.543 ms/commit | 1.778 | 15 | 23 MB | 4 MB | 1.1x slower | PASS |
| depot_commit | `depot_commit__pages=320__random` | rocksdb | 5.794 ms/commit | 7.130 | 15 | 96 MB | 22 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=320__random` | postgres | 21.339 ms/commit | 36.694 | 15 | 32 MB | 35 MB | 3.7x slower | PASS |
| depot_commit | `depot_commit__pages=320__random` | sangstore | 7.137 ms/commit | 7.445 | 15 | 48 MB | 22 MB | 1.2x slower | PASS |
| depot_commit | `depot_commit__pages=64__compressible` | rocksdb | 0.321 ms/commit | 0.347 | 15 | 61 MB | 1 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=64__compressible` | postgres | 2.582 ms/commit | 2.772 | 15 | 18 MB | 8 MB | 8.0x slower | PASS |
| depot_commit | `depot_commit__pages=64__compressible` | sangstore | 0.318 ms/commit | 0.436 | 15 | 17 MB | 1 MB | 1.0x faster | PASS |
| depot_commit | `depot_commit__pages=64__random` | rocksdb | 1.163 ms/commit | 1.250 | 15 | 67 MB | 4 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=64__random` | postgres | 6.105 ms/commit | 22.825 | 15 | 21 MB | 13 MB | 5.2x slower | PASS |
| depot_commit | `depot_commit__pages=64__random` | sangstore | 1.538 ms/commit | 1.643 | 15 | 22 MB | 4 MB | 1.3x slower | PASS |
| depot_commit | `depot_commit__pages=8__compressible` | rocksdb | 0.075 ms/commit | 0.086 | 15 | 60 MB | 0 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=8__compressible` | postgres | 1.947 ms/commit | 2.207 | 15 | 17 MB | 8 MB | 25.9x slower | PASS |
| depot_commit | `depot_commit__pages=8__compressible` | sangstore | 0.050 ms/commit | 0.122 | 15 | 16 MB | 0 MB | 1.5x faster | PASS |
| depot_commit | `depot_commit__pages=8__random` | rocksdb | 0.182 ms/commit | 0.226 | 15 | 61 MB | 1 MB | baseline | PASS |
| depot_commit | `depot_commit__pages=8__random` | postgres | 2.404 ms/commit | 2.777 | 15 | 18 MB | 9 MB | 13.2x slower | PASS |
| depot_commit | `depot_commit__pages=8__random` | sangstore | 0.182 ms/commit | 0.203 | 15 | 17 MB | 1 MB | 1.0x faster | PASS |
| depot_read | `depot_read__pages=1__random` | rocksdb | 34.2 us/page | 79.4 | 15 | 60 MB | 0 MB | baseline | PASS |
| depot_read | `depot_read__pages=1__random` | postgres | 516.1 us/page | 587.7 | 15 | 17 MB | 8 MB | 15.1x slower | PASS |
| depot_read | `depot_read__pages=1__random` | sangstore | 2.0 us/page | 3.7 | 15 | 16 MB | 0 MB | 17.5x faster | PASS |
| depot_read | `depot_read__pages=320__random` | rocksdb | 135.5 us/page | 141.5 | 15 | 83 MB | 11 MB | baseline | PASS |
| depot_read | `depot_read__pages=320__random` | postgres | 2262 us/page | 2333 | 15 | 31 MB | 22 MB | 16.7x slower | PASS |
| depot_read | `depot_read__pages=320__random` | sangstore | 55.2 us/page | 56.2 | 15 | 36 MB | 11 MB | 2.5x faster | PASS |
| depot_read | `depot_read__pages=64__random` | rocksdb | 39.9 us/page | 40.5 | 15 | 64 MB | 2 MB | baseline | PASS |
| depot_read | `depot_read__pages=64__random` | postgres | 568.4 us/page | 641.7 | 15 | 20 MB | 11 MB | 14.2x slower | PASS |
| depot_read | `depot_read__pages=64__random` | sangstore | 10.3 us/page | 10.5 | 15 | 20 MB | 2 MB | 3.9x faster | PASS |
| depot_read | `depot_read__pages=8__random` | rocksdb | 23.6 us/page | 27.9 | 15 | 60 MB | 0 MB | baseline | PASS |
| depot_read | `depot_read__pages=8__random` | postgres | 294.7 us/page | 342.6 | 15 | 18 MB | 8 MB | 12.5x slower | PASS |
| depot_read | `depot_read__pages=8__random` | sangstore | 2.1 us/page | 3.1 | 15 | 16 MB | 0 MB | 11.0x faster | PASS |
| contended_counter | `contended_counter__tasks=16__hot_keys=4__atomic` | rocksdb | 9333 commits/s | 9333 | 1 | 61 MB | 0 MB | baseline | PASS |
| contended_counter | `contended_counter__tasks=16__hot_keys=4__atomic` | postgres | 4201 commits/s | 4201 | 1 | 20 MB | 8 MB | 2.2x slower | PASS |
| contended_counter | `contended_counter__tasks=16__hot_keys=4__atomic` | sangstore | 230144 commits/s | 230144 | 1 | 17 MB | 0 MB | 24.7x faster | PASS |
| contended_counter | `contended_counter__tasks=16__hot_keys=4__rmw` | rocksdb | 10379 commits/s | 10379 | 1 | 61 MB | 0 MB | baseline | FAIL: final counter equals the number of acked commits; no commit lost an update |
| contended_counter | `contended_counter__tasks=16__hot_keys=4__rmw` | postgres | 653.4 commits/s | 653.4 | 1 | 20 MB | 8 MB | 15.9x slower | PASS |
| contended_counter | `contended_counter__tasks=16__hot_keys=4__rmw` | sangstore | 10355 commits/s | 10355 | 1 | 17 MB | 0 MB | 1.0x slower | PASS |
| contended_counter | `contended_counter__tasks=1__hot_keys=4__atomic` | rocksdb | 73966 commits/s | 73966 | 1 | 60 MB | 0 MB | baseline | PASS |
| contended_counter | `contended_counter__tasks=1__hot_keys=4__atomic` | postgres | 554.8 commits/s | 554.8 | 1 | 18 MB | 8 MB | 133.3x slower | PASS |
| contended_counter | `contended_counter__tasks=1__hot_keys=4__atomic` | sangstore | 268343 commits/s | 268343 | 1 | 16 MB | 0 MB | 3.6x faster | PASS |
| contended_counter | `contended_counter__tasks=1__hot_keys=4__rmw` | rocksdb | 68756 commits/s | 68756 | 1 | 60 MB | 0 MB | baseline | PASS |
| contended_counter | `contended_counter__tasks=1__hot_keys=4__rmw` | postgres | 568.5 commits/s | 568.5 | 1 | 18 MB | 8 MB | 120.9x slower | PASS |
| contended_counter | `contended_counter__tasks=1__hot_keys=4__rmw` | sangstore | 206291 commits/s | 206291 | 1 | 16 MB | 0 MB | 3.0x faster | PASS |
| contended_counter | `contended_counter__tasks=4__hot_keys=4__atomic` | rocksdb | 8834 commits/s | 8834 | 1 | 60 MB | 0 MB | baseline | PASS |
| contended_counter | `contended_counter__tasks=4__hot_keys=4__atomic` | postgres | 1152 commits/s | 1152 | 1 | 18 MB | 8 MB | 7.7x slower | PASS |
| contended_counter | `contended_counter__tasks=4__hot_keys=4__atomic` | sangstore | 229495 commits/s | 229495 | 1 | 16 MB | 0 MB | 26.0x faster | PASS |
| contended_counter | `contended_counter__tasks=4__hot_keys=4__rmw` | rocksdb | 5983 commits/s | 5983 | 1 | 60 MB | 0 MB | baseline | PASS |
| contended_counter | `contended_counter__tasks=4__hot_keys=4__rmw` | postgres | 747.3 commits/s | 747.3 | 1 | 18 MB | 8 MB | 8.0x slower | PASS |
| contended_counter | `contended_counter__tasks=4__hot_keys=4__rmw` | sangstore | 8832 commits/s | 8832 | 1 | 17 MB | 0 MB | 1.5x faster | PASS |
| reopen | `reopen__keys=10000` | rocksdb | 0.03471 s | 0.03471 | 1 | 64 MB | 0 MB | baseline | PASS |
| reopen | `reopen__keys=10000` | postgres | 0.01179 s | 0.01179 | 1 | 20 MB | 10 MB | 2.9x slower | PASS |
| reopen | `reopen__keys=10000` | sangstore | 0.005818 s | 0.005818 | 1 | 23 MB | 1 MB | 6.0x slower | PASS |
| reopen | `reopen__keys=1000000` | rocksdb | 0.5496 s | 0.5496 | 1 | 382 MB | 17 MB | baseline | PASS |
| reopen | `reopen__keys=1000000` | postgres | 0.01026 s | 0.01026 | 1 | 179 MB | 234 MB | 53.6x slower | PASS |
| reopen | `reopen__keys=1000000` | sangstore | 0.5002 s | 0.5002 | 1 | 557 MB | 141 MB | 1.1x slower | PASS |
