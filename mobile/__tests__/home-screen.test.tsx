import { expect, test } from '@jest/globals';
import { renderRouter, screen } from 'expo-router/testing-library';

test('the app starts on the home screen', async () => {
  await renderRouter('./app');

  expect(screen.getByText('Project foundations. No features yet.')).toBeTruthy();
});
