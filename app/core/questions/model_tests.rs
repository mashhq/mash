use super::Model;
use crate::config::{Reasoning, ReasoningEffort};

#[test]
fn questions_disable_reasoning_without_sending_an_unsupported_parameter() {
    let model = Model {
        base_url: "http://localhost/v1".into(),
        token: "test".into(),
        model: "planner".into(),
        strong: "reader".into(),
        reasoning: Reasoning {
            effort: Some(ReasoningEffort::Low),
            max_tokens: Some(4000),
        },
    };
    for capability in [None, Some(true), Some(false)] {
        let planner = model.endpoint(capability);
        let reader = model.reading_endpoint(capability);
        assert_eq!(planner.model, "planner");
        assert_eq!(reader.model, "reader");
        for endpoint in [planner, reader] {
            assert_eq!(endpoint.reasoning.max_tokens, None);
            assert_eq!(
                endpoint.reasoning.effort,
                if capability == Some(false) {
                    None
                } else {
                    Some(ReasoningEffort::None)
                }
            );
        }
    }
}
