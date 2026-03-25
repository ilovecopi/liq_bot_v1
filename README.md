# Aave on Aptos 清算ボット

## 構成

```
liquidation/
├── offchain/   Rust 製監視ボット（唯一の常駐プロセス）
└── onchain/    Move 製清算エグゼキュータ（一度だけデプロイ）
```

`offchain/` が常時稼働し、清算候補を検出すると `onchain/` のエントリ関数を Aptos TX として呼び出す。`onchain/` は別途起動しない。

---

## クイックスタート

### 1. Move パッケージをデプロイ（初回のみ）

```bash
cd onchain/onchain

aptos move deploy \
  --profile testnet \
  --named-addresses \
    liquidation_executor=<YOUR_ADDRESS>,\
    aave_pool=<AAVE_POOL_ADDRESS>,\
    aave_acl=<AAVE_ACL_ADDRESS>,\
    aave_config=<AAVE_CONFIG_ADDRESS>,\
    aave_math=<AAVE_MATH_ADDRESS>,\
    aave_oracle=<AAVE_ORACLE_ADDRESS>,\
    data_feeds=<DATA_FEEDS_ADDRESS>,\
    aave_oracle_racc_address=<RACC_ADDRESS>,\
    platform=<PLATFORM_ADDRESS>
```

デプロイ後、`offchain/config/local.yaml` の `onchain.module_address` を更新する。

### 2. Rust ボットを起動

```bash
cd offchain

# 設定ファイルを作成
cp config.example.yaml config/local.yaml
# config/local.yaml を編集: module_address / aave_pool_address / oracle_address を設定

# ドライラン（TX 送信なし）で動作確認
cargo run --release -- --config config/local.yaml

# 本番実行（TX を実際に送信）
BOT__SIGNER__PRIVATE_KEY_HEX=0x<64文字Hex> \
cargo run --release -- --config config/local.yaml
```

`execution.dry_run: false` + `BOT__SIGNER__PRIVATE_KEY_HEX` 設定で実際に TX を送信する。

---

## 設定

| キー | 説明 | デフォルト |
|------|------|-----------|
| `execution.dry_run` | `true` = TX 送信なし | `true` |
| `onchain.module_address` | デプロイ済みモジュールアドレス | （必須） |
| `onchain.aave_pool_address` | Aave プールアドレス | （必須） |
| `onchain.oracle_address` | Aave オラクルアドレス | （必須） |
| `signer.account_address` | operator アカウント | （dry_run=false 時必須） |
| `BOT__SIGNER__PRIVATE_KEY_HEX` | Ed25519 秘密鍵 (32B hex) | （dry_run=false 時必須） |

全項目は `config.example.yaml` 参照。環境変数 `BOT__<SECTION>__<KEY>` で YAML の値を上書きできる。

---

## E2E フロー

```
[1] IndexerAdapter でポジション一覧を取得
[2] HF < hf_execute のユーザーを候補として検出
[3] PlanBuilder で ExecutionPlan を構築（アセット選択・利益試算）
[4] RevalidationService で最新 HF を再確認
[5] QuoteRevalidationService で min_out / min_profit / deadline を再確認
[6] AptosSender で TX を送信:
      POST /transactions/encode_submission → Ed25519 署名 → POST /transactions
[7] TX 確定を待機、結果をログ出力
[8] ループ継続
```

### オンチェーン ABI

```
executor::execute_liquidation(
    target_user: address,
    debt_asset: address,       // FA metadata アドレス
    collateral_asset: address, // FA metadata アドレス
    debt_to_cover: u256,
    use_flash_loan: bool,
    flash_loan_asset: address,
    flash_loan_amount: u256,
    dex_id: u8,
    min_out: u256,
    min_profit: u256,
    deadline: u64,
    swap_params: vector<u8>,
)
```

---

## テスト

```bash
# Rust ユニット・統合テスト
cd offchain && cargo test

# Move テスト
cd onchain/onchain
aptos move test \
  --named-addresses \
    liquidation_executor=0xCAFE,\
    aave_pool=0xAA01,\
    aave_acl=0xAA02,\
    aave_config=0xAA03,\
    aave_math=0xAA04,\
    aave_oracle=0xAA05,\
    data_feeds=0xAA06,\
    aave_oracle_racc_address=0xAA07,\
    platform=0xAA08
```

---

## 残作業

| 項目 | 場所 |
|------|------|
| DEX アダプター実装 (dex_id 1,2,3…) | `onchain/sources/dex_adapter_mock.move` |
| swap_params BCS エンコーディング | `offchain/src/strategies/swap_planner.rs` |
| Aave 公式アドレス確認 (mainnet) | `onchain/Move.toml` |
| FA store 事前作成 | オンチェーン executor 呼び出し前 |
