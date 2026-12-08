//! lifecycle (DESIGN.md 3.2): the demo as a test. Create a token, purchases by several
//! wallets, bets by five wallets on both sides, `observe` at half, sell-out, `migrate`,
//! `settle`, every owner claims; every balance checked.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

const BETTOR_START: u64 = 2 * SOL;
const BUYER_START: u64 = 50 * SOL;
const WHALE_START: u64 = 100 * SOL;
const CRANK_START: u64 = SOL;
const CREATOR_START: u64 = 10 * SOL;

#[test]
fn the_demo_as_a_test() {
    let mut env = setup();
    let fee_vault = dumfun::fee_vault_pda();
    let fee_vault_start = balance(&env, &fee_vault);
    let fee_recipient_start = balance(&env, &env.fee_recipient.pubkey());
    let mut launchpad_fees = 0u64; // the launchpad's 1% on every purchase

    let creator = wallet(&mut env, CREATOR_START);
    let buyers: Vec<Keypair> = (0..3).map(|_| wallet(&mut env, BUYER_START)).collect();
    let mut buyer_spent = [0u64; 3];
    let whale = wallet(&mut env, WHALE_START);
    let crank = wallet(&mut env, CRANK_START);
    let mut crank_fees = 0u64;

    // Five bettors: A, B, C, D, E.
    let bettors: Vec<Keypair> = (0..5).map(|_| wallet(&mut env, BETTOR_START)).collect();
    let (a, b, c, d, e) = (0, 1, 2, 3, 4);
    let mut network_fees = [0u64; 5];

    // ---- 1. Launch, with a first purchase of 1 SOL in the same transaction ----
    let launch = create_token(&mut env, &creator, Some(SOL));
    let mint = launch.mint;
    let t0 = launch.created_at;
    let first_buy = launch.first_buy.expect("first purchase");
    launchpad_fees += first_buy.fee;
    // Everything the creator paid is in the accounts the launch created (mint, curve,
    // curve vault with the price of the first purchase, token vault, metadata, the
    // creator's token account), the launchpad's fee and the network fee.
    let created = [
        mint,
        curve_address(&mint),
        dumfun::curve_vault_pda(&mint),
        dumfun::token_vault(&mint),
        metaplex::metadata_pda(&mint),
        ata(&creator.pubkey(), &mint),
    ];
    let held_by_new_accounts: u64 = created.iter().map(|x| balance(&env, x)).sum();
    let creator_spent = CREATOR_START - balance(&env, &creator.pubkey());
    assert_eq!(creator_spent, held_by_new_accounts + first_buy.fee + launch.tx.fee);
    assert_eq!(tokens_of(&env, &creator.pubkey(), &mint), first_buy.tokens_out);
    assert_eq!(balance(&env, &fee_vault) - fee_vault_start, launchpad_fees);
    assert_eq!(curve_fields(&env, &mint).completed_at, 0);
    assert!(try_market(&env, &mint).is_none(), "no market before the first bet");

    // ---- 2. Purchases by three wallets in the first minutes ----
    warp_by(&mut env, 60);
    for (i, amount) in [2 * SOL, 3 * SOL, 3 * SOL / 2].into_iter().enumerate() {
        let bought = buy_sol(&mut env, &buyers[i], &mint, amount);
        launchpad_fees += bought.quote.fee;
        buyer_spent[i] += bought.spent();
        assert_eq!(balance(&env, &buyers[i].pubkey()), BUYER_START - buyer_spent[i]);
        warp_by(&mut env, 20);
    }
    assert!(curve_fields(&env, &mint).real_token_reserves > MIN_TOKENS_LEFT);

    // ---- 3. Five wallets bet, on both sides, ten minutes in ----
    warp_to(&mut env, t0 + 600);
    let market_addr = market_address(&mint);
    let market_cost = market_creation_cost(&env); // MARKET_RESERVE at today's rent price
    let pos_rent = position_rent(&env);

    // A's bet creates the market and A's position: A pays the stake, the market's reserve,
    // the position's rent and the network fee. (Checked by hand here; bet_ok checks the
    // same for the other bets.)
    let tx = bet(&mut env, &bettors[a], &mint, YES, 250_000_000).expect("A's bet");
    network_fees[a] += tx.fee;
    assert_eq!(
        balance(&env, &bettors[a].pubkey()),
        BETTOR_START - 250_000_000 - market_cost - pos_rent - tx.fee
    );
    assert_eq!(balance(&env, &market_addr), market_cost + 250_000_000);
    assert_eq!(balance(&env, &position_of(&mint, &bettors[a].pubkey())), pos_rent);
    assert_eq!(
        market(&env, &mint),
        MarketAccount {
            discriminator: MARKET_DISCRIMINATOR,
            mint,
            created_at: t0,
            yes_pool: 250_000_000,
            no_pool: 0,
            paid_out: 0,
            settled_at: 0,
            state: STATE_OPEN,
            bump: market_bump(&mint),
            half_sold_seen: 0,
            halt_seen: 0,
            reserved: [0; 28],
        }
    );

    // The others: C NO 0.2, B YES 0.09, D NO 0.14, E YES 0.03 and NO 0.07.
    let plan = [
        (c, NO, 200_000_000),
        (b, YES, 90_000_000),
        (d, NO, 140_000_000),
        (e, YES, 30_000_000),
        (e, NO, 70_000_000),
    ];
    for (who, side, amount) in plan {
        warp_by(&mut env, 30);
        network_fees[who] += bet_ok(&mut env, &bettors[who], &mint, side, amount).fee;
    }

    let yes_stakes = [250_000_000, 90_000_000, 0, 0, 30_000_000];
    let no_stakes = [0, 0, 200_000_000, 140_000_000, 70_000_000];
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool), (370_000_000, 410_000_000));
    assert_eq!(balance(&env, &market_addr), market_cost + 780_000_000);
    for i in 0..5 {
        let me = bettors[i].pubkey();
        let p = position(&env, &mint, &me);
        assert_eq!((p.yes_amount, p.no_amount), (yes_stakes[i], no_stakes[i]));
        assert_eq!(balance(&env, &position_of(&mint, &me)), pos_rent);
        let creation = if i == a { market_cost } else { 0 };
        assert_eq!(
            balance(&env, &me),
            BETTOR_START - yes_stakes[i] - no_stakes[i] - pos_rent - creation - network_fees[i],
            "bettor {i} after betting"
        );
    }

    // ---- 4. One hour in: purchases take the curve past half; the crank observes ----
    warp_to(&mut env, t0 + 3_600);
    let bought = buy_until_below(&mut env, &buyers[1], &mint, MIN_TOKENS_LEFT);
    launchpad_fees += bought.quote.fee;
    buyer_spent[1] += bought.spent();
    assert_eq!(balance(&env, &buyers[1].pubkey()), BUYER_START - buyer_spent[1]);
    let left = curve_fields(&env, &mint).real_token_reserves;
    assert!(left < MIN_TOKENS_LEFT);
    println!("curve past half: {left} base units left, {} under the limit", MIN_TOKENS_LEFT - left);

    let tx = observe(&mut env, &crank, &mint).expect("observe at half");
    crank_fees += tx.fee;
    let m = market(&env, &mint);
    assert_eq!((m.half_sold_seen, m.halt_seen, m.state), (1, 0, STATE_OPEN));
    assert_eq!(balance(&env, &market_addr), market_cost + 780_000_000, "observe moves no SOL");
    assert_eq!(balance(&env, &crank.pubkey()), CRANK_START - crank_fees);

    // ---- 5. Two hours in: the sell-out ----
    warp_to(&mut env, t0 + 7_200);
    let sell_out_buy = sell_out(&mut env, &whale, &mint);
    launchpad_fees += sell_out_buy.quote.fee;
    assert_eq!(balance(&env, &whale.pubkey()), WHALE_START - sell_out_buy.spent());
    let curve = curve_fields(&env, &mint);
    assert_eq!((curve.real_token_reserves, curve.completed_at), (0, t0 + 7_200));
    assert_eq!(
        balance(&env, &fee_vault) - fee_vault_start,
        launchpad_fees,
        "the launchpad took exactly its fee on every purchase"
    );
    println!(
        "sell-out: {} for {} tokens, completed_at = created_at + 7200",
        sol(sell_out_buy.spent()),
        sell_out_buy.quote.tokens_out
    );

    // ---- 6. The crank moves the token to Raydium; it pays only the network fee ----
    warp_by(&mut env, 5);
    let tx = migrate_to_raydium(&mut env, &crank, &mint);
    crank_fees += tx.fee;
    assert_eq!(balance(&env, &crank.pubkey()), CRANK_START - crank_fees);
    assert_eq!(balance(&env, &market_addr), market_cost + 780_000_000, "migrate moves no market SOL");

    // ---- 7. The crank settles: YES won ----
    warp_by(&mut env, 5);
    let tx = settle(&mut env, &crank, &mint).expect("settle");
    crank_fees += tx.fee;
    let settled_at = now(&env);
    let m = market(&env, &mint);
    assert_eq!(m.state, STATE_YES_WON);
    assert_eq!(m.settled_at, settled_at);
    assert_eq!((m.yes_pool, m.no_pool, m.paid_out), (370_000_000, 410_000_000, 0));
    assert_eq!((m.half_sold_seen, m.halt_seen), (1, 0));
    assert_eq!(balance(&env, &crank.pubkey()), CRANK_START - crank_fees, "the crank paid only fees");
    assert_eq!(balance(&env, &market_addr), market_cost + 780_000_000, "settle moves no SOL");

    // ---- 8. Every owner claims ----
    // By hand, from the table of DESIGN 2.6 (YES pool 0.37 SOL, NO pool 0.41 SOL):
    //   A: 250,000,000 + floor(250,000,000 x 410,000,000 / 370,000,000) = 527,027,027
    //   B:  90,000,000 + floor( 90,000,000 x 410,000,000 / 370,000,000) = 189,729,729
    //   E:  30,000,000 + floor( 30,000,000 x 410,000,000 / 370,000,000) =  63,243,243
    //       (E's 0.07 SOL on NO is lost)
    //   C, D: 0, and their position's rent back.
    // Sum 779,999,999: one lamport of dust stays in the market.
    let payouts = [527_027_027u64, 189_729_729, 0, 0, 63_243_243];
    for i in 0..5 {
        let p = position(&env, &mint, &bettors[i].pubkey());
        assert_eq!(
            payout_by_table(m.state, p.yes_amount, p.no_amount, m.yes_pool, m.no_pool),
            payouts[i],
            "the hand-computed amount for bettor {i}"
        );
    }

    // A claims, checked by hand: the payout plus the position's rent, less the network fee.
    warp_by(&mut env, 60);
    let a_before = balance(&env, &bettors[a].pubkey());
    let tx = claim(&mut env, &bettors[a], &mint).expect("A's claim");
    network_fees[a] += tx.fee;
    assert_eq!(balance(&env, &bettors[a].pubkey()), a_before + payouts[a] + pos_rent - tx.fee);
    assert_eq!(balance(&env, &position_of(&mint, &bettors[a].pubkey())), 0);
    assert!(try_position(&env, &mint, &bettors[a].pubkey()).is_none(), "A's position is closed");
    assert_eq!(market(&env, &mint).paid_out, payouts[a]);
    assert_eq!(balance(&env, &market_addr), market_cost + 780_000_000 - payouts[a]);

    // The others with claim_ok, which checks the same for each.
    for i in [c, b, e, d] {
        warp_by(&mut env, 60);
        let (paid, tx) = claim_ok(&mut env, &bettors[i], &mint);
        assert_eq!(paid, payouts[i], "bettor {i}");
        network_fees[i] += tx.fee;
    }

    // ---- 9. The end: every balance ----
    let m = market(&env, &mint);
    let total_paid: u64 = payouts.iter().sum();
    assert_eq!(total_paid, 779_999_999);
    assert_eq!(m.paid_out, total_paid);
    assert!(m.paid_out <= m.yes_pool + m.no_pool);
    assert_eq!(m.state, STATE_YES_WON);
    assert_eq!(m.settled_at, settled_at);
    let dust = m.yes_pool + m.no_pool - m.paid_out;
    assert_eq!(dust, 1);
    assert_eq!(balance(&env, &market_addr), market_cost + dust, "the market keeps its reserve and the dust");
    assert!(balance(&env, &market_addr) >= MARKET_RESERVE);

    for i in 0..5 {
        let me = bettors[i].pubkey();
        assert!(try_position(&env, &mint, &me).is_none(), "position {i} is closed");
        assert_eq!(balance(&env, &position_of(&mint, &me)), 0);
        let creation = if i == a { market_cost } else { 0 };
        let expected = BETTOR_START - yes_stakes[i] - no_stakes[i] - creation - network_fees[i] + payouts[i];
        assert_eq!(balance(&env, &me), expected, "bettor {i} at the end");
        println!(
            "bettor {i}: staked {} YES / {} NO, received {}, ends with {}",
            sol(yes_stakes[i]),
            sol(no_stakes[i]),
            sol(payouts[i]),
            sol(balance(&env, &me))
        );
    }
    // Winners gained, losers lost exactly their stakes (plus network fees).
    assert!(balance(&env, &bettors[a].pubkey()) > BETTOR_START - market_cost - network_fees[a]);
    assert_eq!(
        balance(&env, &bettors[c].pubkey()),
        BETTOR_START - 200_000_000 - network_fees[c]
    );

    // Everybody else: buyers, whale, creator, crank, the fee recipient.
    for i in 0..3 {
        assert_eq!(balance(&env, &buyers[i].pubkey()), BUYER_START - buyer_spent[i], "buyer {i}");
    }
    assert_eq!(balance(&env, &whale.pubkey()), WHALE_START - sell_out_buy.spent());
    assert_eq!(balance(&env, &creator.pubkey()), CREATOR_START - creator_spent);
    assert_eq!(balance(&env, &crank.pubkey()), CRANK_START - crank_fees);
    assert_eq!(balance(&env, &env.fee_recipient.pubkey()), fee_recipient_start);

    // The launchpad side of the story: sold out within the 7 days, moved to Raydium.
    let state = dumfun::curve_state(&env.svm, &mint);
    assert!(state.complete && state.migrated);
    assert_eq!(state.completed_at, t0 + 7_200);
    assert!(state.completed_at < t0 + OUTCOME_SECONDS);
}
