(() => {
  'use strict';

  const chunkSeconds = (rate) => 8 * Math.min(1, rate);
  const sampleRate = 48000;

  class PreviewAudio {
    constructor(load, onError) {
      this.load = load;
      this.onError = onError;
      this.decoder = new OfflineAudioContext(2, 1, sampleRate);
      this.chunks = new Map();
      this.scheduled = new Map();
      this.loading = Promise.resolve();
      this.levels = new Map();
      this.clock = null;
      this.context = null;
      this.closed = false;
    }

    chunk(index, rate) {
      const key = `${index}:${rate}`;
      const existing = this.chunks.get(key);
      if (existing) return existing.task;

      const task = this.loading.then(async () => {
        if (this.closed || this.chunks.get(key)?.task !== task) return [];
        const tracks = await this.load(index, rate);
        return Promise.all(tracks.map(async ({ index, url }) => {
          const response = await fetch(url);
          if (!response.ok) throw new Error(`HTTP ${response.status}`);
          const buffer = await this.decoder.decodeAudioData(await response.arrayBuffer());
          let peak = 0;
          for (let channel = 0; channel < buffer.numberOfChannels; channel++) {
            for (const sample of buffer.getChannelData(channel)) peak = Math.max(peak, Math.abs(sample));
          }
          return { index, buffer, peak };
        }));
      });
      this.chunks.set(key, { index, rate, task });
      this.loading = task.catch(() => {});
      return task;
    }

    activate() {
      this.context ??= new AudioContext({ sampleRate });
      this.context.resume().catch(this.onError);
    }

    setLevels(levels) {
      this.levels = levels;
      this.applyLevels();
    }

    applyLevels() {
      const now = this.context?.currentTime ?? 0;
      for (const entry of this.scheduled.values()) {
        if (!entry.output) continue;
        let peak = 0;
        for (const { index, gain, peak: trackPeak } of entry.tracks) {
          const level = this.levels.get(index) ?? 0;
          gain.gain.value = level;
          peak += level * trackPeak;
        }
        entry.safeGain = peak > .95 ? .95 / peak : 1;
      }

      for (const [index, entry] of this.scheduled) {
        if (!entry.output || entry.end <= now) continue;
        const before = this.scheduled.get(index - 1);
        const after = this.scheduled.get(index + 1);
        const safe = entry.safeGain;
        const startGain = Math.min(safe, before?.safeGain ?? safe);
        const endGain = Math.min(safe, after?.safeGain ?? safe);
        const ramp = Math.min(.025, (entry.end - entry.start) / 2);
        const at = Math.max(now, entry.start);
        const value = at < entry.start + ramp
          ? startGain + (safe - startGain) * (at - entry.start) / ramp
          : at > entry.end - ramp
            ? safe + (endGain - safe) * (at - entry.end + ramp) / ramp
            : safe;
        const parameter = entry.output.gain;
        parameter.cancelScheduledValues(now);
        parameter.setValueAtTime(value, at);
        for (const [time, gain] of [[entry.start + ramp, safe], [entry.end - ramp, safe], [entry.end, endGain]]) {
          if (time > at) parameter.linearRampToValueAtTime(gain, time);
        }
      }
    }

    pause() {
      this.clock = null;
      this.scheduled.forEach(({ output, tracks }) => {
        if (!output) return;
        for (const { source } of tracks) source.stop();
        output.disconnect();
      });
      this.scheduled.clear();
    }

    close() {
      this.closed = true;
      this.pause();
      this.chunks.clear();
      this.context?.close().catch(() => {});
    }

    sync(position, rate) {
      if (this.context?.state !== 'running') return;
      const now = this.context.currentTime;
      const clock = this.clock;
      const expected = clock && clock.position + Math.max(0, now - clock.time) * clock.rate;
      if (!clock || clock.rate !== rate || Math.abs(expected - position) > Math.max(.3, rate * .12)) {
        this.pause();
        this.clock = { position, time: now + .025, rate };
      }

      const index = Math.floor(position / chunkSeconds(rate));
      for (const [key, chunk] of this.chunks) {
        if (chunk.rate !== rate || chunk.index < index - 1 || chunk.index > index + 1) this.chunks.delete(key);
      }
      for (const [key, entry] of this.scheduled) {
        if (key >= index - 1) continue;
        entry.output?.disconnect();
        this.scheduled.delete(key);
      }
      this.schedule(index);
      this.schedule(index + 1);
    }

    schedule(index) {
      if (this.scheduled.has(index)) return;
      const clock = this.clock;
      const entry = { output: null, tracks: [] };
      this.scheduled.set(index, entry);
      this.chunk(index, clock.rate).then((tracks) => {
        if (this.clock !== clock || this.scheduled.get(index) !== entry || !tracks.length) return;

        // All tracks share this clock and start at the same sample offset.
        const seconds = chunkSeconds(clock.rate);
        const nominal = clock.time + (index * seconds - clock.position) / clock.rate;
        const when = Math.max(nominal, this.context.currentTime + .004);
        const offset = when - nominal;
        const remaining = seconds / clock.rate - offset;
        if (remaining <= 0) return;

        entry.start = when;
        entry.end = nominal + seconds / clock.rate;
        entry.output = this.context.createGain();
        entry.output.connect(this.context.destination);
        for (const { index, buffer, peak } of tracks) {
          if (offset >= buffer.duration) continue;
          const source = this.context.createBufferSource();
          const gain = this.context.createGain();
          source.buffer = buffer;
          source.connect(gain);
          gain.connect(entry.output);
          entry.tracks.push({ index, source, gain, peak });
        }
        this.applyLevels();
        for (const { source } of entry.tracks) {
          source.start(when, offset, Math.min(remaining, source.buffer.duration - offset));
        }
      }).catch((error) => {
        if (this.clock === clock) this.onError(error);
      });
    }
  }

  window.PreviewAudio = PreviewAudio;
})();
