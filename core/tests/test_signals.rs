#[cfg(test)]
mod tests {
    use solmm_core::signals::engine::{SignalEngine, Signal};
    use solmm_core::streaming::stream_client::AccountUpdate;
    use solmm_core::dex::pumpfun::PumpFunState;
    use solana_sdk::pubkey::Pubkey;
    use bytemuck::bytes_of;

    #[tokio::test]
    async fn test_signal_engine_threshold() {
        let engine = SignalEngine::new(1.0); // 1 SOL threshold
        let mut rx = engine.subscribe();
        let pool_id = Pubkey::new_unique();

        // 1. Initial State (10 SOL)
        let mut state = PumpFunState::default();
        state.virtual_sol_reserves = 10_000_000_000;

        engine.process_update(AccountUpdate {
            pubkey: pool_id,
            slot: 1,
            data: bytes_of(&state).to_vec(),
        }).await;

        // 2. Buy below threshold (0.5 SOL)
        state.virtual_sol_reserves = 10_500_000_000;
        engine.process_update(AccountUpdate {
            pubkey: pool_id,
            slot: 2,
            data: bytes_of(&state).to_vec(),
        }).await;

        // Verify no signal
        assert!(rx.try_recv().is_err());

        // 3. Buy above threshold (1.5 SOL)
        state.virtual_sol_reserves = 12_000_000_000;
        engine.process_update(AccountUpdate {
            pubkey: pool_id,
            slot: 3,
            data: bytes_of(&state).to_vec(),
        }).await;

        // Verify signal
        match rx.recv().await.unwrap() {
            Signal::AutoSell { mint, inflow_sol } => {
                assert_eq!(mint, pool_id);
                assert!(inflow_sol >= 1.5);
            },
            _ => panic!("Expected AutoSell signal"),
        }
    }
}
