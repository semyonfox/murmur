#ifndef apple_intelligence_bridge_h
#define apple_intelligence_bridge_h


#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    char* response;
    int success;
    char* error_message; // Only valid when success = 0
} AppleLLMResponse;

int is_apple_intelligence_available(void);

AppleLLMResponse* process_text_with_system_prompt_apple(const char* system_prompt, const char* user_content, int max_tokens);

// Free memory allocated by the Apple LLM response
void free_apple_llm_response(AppleLLMResponse* response);

#ifdef __cplusplus
}
#endif

#endif
