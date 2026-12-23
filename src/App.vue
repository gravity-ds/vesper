<script setup lang="ts">
import { onMounted } from 'vue';
import { RouterView } from 'vue-router';
import BigPictureHud from '@/components/BigPictureHud.vue';
import FeedbackPulse from '@/components/FeedbackPulse.vue';
import HandoffReceiver from '@/components/HandoffReceiver.vue';
import HandoffWheel from '@/components/HandoffWheel.vue';
import SourceHandoffHud from '@/components/SourceHandoffHud.vue';
import ToastHost from '@/components/ToastHost.vue';
import WindowChrome from '@/components/WindowChrome.vue';
import { useHandoffStore } from '@/stores/handoff';

const handoff = useHandoffStore();
onMounted(() => {
  void handoff.init();
});
</script>

<template>
  <RouterView />
  <WindowChrome />
  <HandoffWheel />
  <SourceHandoffHud />
  <HandoffReceiver />
  <ToastHost />
  <FeedbackPulse />
  <BigPictureHud />
</template>
