//go:build android

#include <jni.h>
#include <stdlib.h>
#include <stdint.h>

extern char* GoCallJson(char* method, char* payload);
extern void* GoReadHandleBytes(int64_t handleID, int64_t offset, int32_t length, int32_t* outLen);
extern void GoFree(void* ptr);

JNIEXPORT jstring JNICALL
Java_com_mobilerclone_rclone_RcloneNative_callJson(
    JNIEnv* env,
    jobject thiz,
    jstring jMethod,
    jstring jPayload
) {
    (void)thiz;
    const char* method = (*env)->GetStringUTFChars(env, jMethod, NULL);
    const char* payload = (*env)->GetStringUTFChars(env, jPayload, NULL);

    char* result = GoCallJson((char*)method, (char*)payload);

    (*env)->ReleaseStringUTFChars(env, jMethod, method);
    (*env)->ReleaseStringUTFChars(env, jPayload, payload);

    jstring jResult = (*env)->NewStringUTF(env, result ? result : "{\"ok\":false,\"error\":\"null result\"}");
    if (result != NULL) {
        GoFree(result);
    }
    return jResult;
}

JNIEXPORT jbyteArray JNICALL
Java_com_mobilerclone_rclone_RcloneNative_readHandleBytes(
    JNIEnv* env,
    jobject thiz,
    jlong handleId,
    jlong offset,
    jint length
) {
    (void)thiz;
    int32_t outLen = 0;
    void* buf = GoReadHandleBytes((int64_t)handleId, (int64_t)offset, (int32_t)length, &outLen);
    if (outLen < 0) {
        if (buf != NULL) {
            GoFree(buf);
        }
        return NULL;
    }
    jbyteArray arr = (*env)->NewByteArray(env, (jsize)outLen);
    if (arr != NULL && outLen > 0 && buf != NULL) {
        (*env)->SetByteArrayRegion(env, arr, 0, (jsize)outLen, (const jbyte*)buf);
    }
    if (buf != NULL) {
        GoFree(buf);
    }
    return arr;
}
